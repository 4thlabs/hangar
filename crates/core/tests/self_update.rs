//! Hangar's update of itself, against a fake daemon served on port 0 that answers what the test tells it and records
//! each request: what the read and the start inspect, and the relay the start creates, removes and starts.

use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt as _;
use std::sync::{Arc, Mutex};

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{Method, StatusCode, Uri, header::CONTENT_TYPE};
use axum::response::Response;
use hangar_core::{
    Docker, DockerError, SelfUpdateError, SelfUpdateOutcome, SelfUpdateRun, SelfUpdateStatus,
    SelfUpdateTarget, SelfUpdateUnavailable,
};
use serde_json::{Value, json};

/// The hostname of Hangar's container, its short id.
const HANGAR: &str = "4f1c2a9e7b3d";

/// The relay's name.
const RELAY: &str = "hangar-self-update";

/// When compose created Hangar's container, by the daemon's clock.
const CREATED: &str = "2026-12-02T08:00:00.5Z";

/// A request the fake daemon got.
#[derive(Debug, Clone)]
struct Request {
    method: Method,
    path: String,
    query: Option<String>,
    body: Option<Value>,
}

/// A daemon that answers each `METHOD /path` as the test says, Docker's 404 of a container that does not exist
/// otherwise, and records the requests.
#[derive(Debug, Default)]
struct FakeDaemon {
    answers: Mutex<HashMap<String, (StatusCode, Value)>>,
    requests: Mutex<Vec<Request>>,
}

impl FakeDaemon {
    /// Serves the daemon on port 0, and a client of it.
    async fn serve() -> (Arc<Self>, Docker) {
        let daemon = Arc::new(Self::default());
        let router = axum::Router::new()
            .fallback(Self::answer)
            .with_state(Arc::clone(&daemon));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port");
        let address = listener.local_addr().expect("its address");

        tokio::spawn(async move { axum::serve(listener, router).await });

        let docker = Docker::with_host(&format!("tcp://{address}")).expect("a client");

        (daemon, docker)
    }

    /// Serves the daemon, Hangar's container inspected as `hangar`, the relay as `relay` when there is one, and its
    /// create, start and remove answered as Docker does.
    async fn with(hangar: &Value, relay: Option<&Value>) -> (Arc<Self>, Docker) {
        let (daemon, docker) = Self::serve().await;

        daemon
            .on(
                &format!("GET /containers/{HANGAR}/json"),
                StatusCode::OK,
                hangar,
            )
            .on(
                "POST /containers/create",
                StatusCode::CREATED,
                &json!({ "Id": "relay-id", "Warnings": [] }),
            )
            .on(
                "POST /containers/relay-id/start",
                StatusCode::NO_CONTENT,
                &Value::Null,
            )
            .on(
                &format!("DELETE /containers/{RELAY}"),
                StatusCode::NO_CONTENT,
                &Value::Null,
            );

        if let Some(relay) = relay {
            daemon.on(
                &format!("GET /containers/{RELAY}/json"),
                StatusCode::OK,
                relay,
            );
        }

        (daemon, docker)
    }

    /// Answers `route`, as `GET /containers/abc/json`, with `status` and `body`; no body for a `null` one.
    fn on(&self, route: &str, status: StatusCode, body: &Value) -> &Self {
        self.answers
            .lock()
            .expect("no test panics with the lock")
            .insert(route.to_owned(), (status, body.clone()));
        self
    }

    /// The requests that were not reads.
    fn changes(&self) -> Vec<Request> {
        self.requests
            .lock()
            .expect("no test panics with the lock")
            .iter()
            .filter(|request| request.method != Method::GET)
            .cloned()
            .collect()
    }

    async fn answer(
        State(daemon): State<Arc<Self>>,
        method: Method,
        uri: Uri,
        body: Bytes,
    ) -> Response {
        let path = uri
            .path()
            .strip_prefix("/v1.44")
            .expect("the API's version")
            .to_owned();
        let route = format!("{method} {path}");

        daemon
            .requests
            .lock()
            .expect("no test panics with the lock")
            .push(Request {
                method,
                path: path.clone(),
                query: uri.query().map(str::to_owned),
                body: serde_json::from_slice(&body).ok(),
            });

        let (status, body) = daemon
            .answers
            .lock()
            .expect("no test panics with the lock")
            .get(&route)
            .cloned()
            .unwrap_or_else(|| {
                (
                    StatusCode::NOT_FOUND,
                    json!({ "message": format!("No such container: {path}") }),
                )
            });
        let body = if body.is_null() {
            Body::empty()
        } else {
            Body::from(body.to_string())
        };

        Response::builder()
            .status(status)
            .header(CONTENT_TYPE, "application/json")
            .body(body)
            .expect("a response")
    }
}

/// Hangar's container as compose creates it from `/srv/hangar/compose.yml` and a shared file, the daemon's socket
/// mounted from `/run/docker.sock`.
fn hangar() -> Value {
    json!({
        "Id": format!("{HANGAR}0000"),
        "Created": CREATED,
        "Image": "sha256:current",
        "State": { "Running": true },
        "Config": {
            "Image": "ghcr.io/4thlabs/hangar:latest",
            "Env": ["PATH=/usr/bin:/bin", "PUID=1000", "DOCKER_HOST=tcp://socket-proxy:2375"],
            "Labels": {
                "com.docker.compose.project": "hangar",
                "com.docker.compose.service": "hangar",
                "com.docker.compose.project.working_dir": "/srv/hangar",
                "com.docker.compose.project.config_files": "/srv/hangar/compose.yml,/srv/shared/proxy.yml",
            },
        },
        "Mounts": [
            { "Type": "bind", "Source": "/srv/hangar/data", "Destination": "/srv/hangar/data" },
            { "Type": "bind", "Source": "/run/docker.sock", "Destination": "/var/run/docker.sock" },
        ],
    })
}

/// A relay that runs, or not.
fn relay(running: bool) -> Value {
    json!({ "Id": "old-relay", "State": { "Running": running } })
}

/// What an update of [`hangar`] pulls and recreates.
fn target() -> SelfUpdateTarget {
    SelfUpdateTarget {
        image: "ghcr.io/4thlabs/hangar:latest".to_owned(),
        project: "hangar".to_owned(),
        service: "hangar".to_owned(),
        working_dir: "/srv/hangar".to_owned(),
        config_files: vec![
            "/srv/hangar/compose.yml".to_owned(),
            "/srv/shared/proxy.yml".to_owned(),
        ],
    }
}

/// The reason of `error`, which must be one.
fn reason(error: SelfUpdateError) -> SelfUpdateUnavailable {
    match error {
        SelfUpdateError::Unavailable(reason) => reason,
        SelfUpdateError::Docker(error) => panic!("a reason, not {error}"),
    }
}

#[tokio::test]
async fn reads_the_project_the_service_and_the_image_compose_started_hangar_from() {
    let (_, docker) = FakeDaemon::with(&hangar(), None).await;

    assert_eq!(
        docker
            .self_update_status(Some(HANGAR))
            .await
            .expect("a status"),
        SelfUpdateStatus {
            target: Ok(target()),
            run: None
        }
    );
}

#[tokio::test]
async fn tells_the_last_update_by_its_relay_and_whether_it_created_this_server() {
    /// Before Hangar's container was created, at `CREATED`, and after.
    const BEFORE: &str = "2026-12-02T08:00:00.25Z";
    const AFTER: &str = "2026-12-02T08:00:00.75Z";
    const NEVER: &str = "0001-01-01T00:00:00Z";

    let run = |outcome, created_this_server| SelfUpdateRun {
        outcome,
        created_this_server,
    };
    let succeeded = Some(SelfUpdateOutcome::Succeeded);
    let failed = Some(SelfUpdateOutcome::Failed);
    let cases = [
        ("running", 0, AFTER, CREATED, run(None, false)),
        ("running", 0, BEFORE, CREATED, run(None, true)),
        ("exited", 0, AFTER, CREATED, run(succeeded, false)),
        ("exited", 0, BEFORE, CREATED, run(succeeded, true)),
        ("exited", 1, AFTER, CREATED, run(failed, false)),
        ("exited", 137, AFTER, CREATED, run(failed, false)),
        ("dead", 0, AFTER, CREATED, run(failed, false)),
        // Never started: its start time is the zero time, before any container.
        ("created", 0, NEVER, CREATED, run(None, false)),
        // Go writes no trailing zero of a fraction: `01Z` sorts after `01.2Z` as text, not as a time.
        (
            "exited",
            0,
            "2026-12-02T08:00:01.2Z",
            "2026-12-02T08:00:01Z",
            run(succeeded, false),
        ),
        ("exited", 0, "garbled", CREATED, run(succeeded, false)),
    ];

    for (status, exit_code, started_at, created, expected) in cases {
        let mut container = hangar();

        container["Created"] = json!(created);

        let running = status == "running";
        let relay = json!({
            "Id": "old-relay",
            "State": {
                "Running": running,
                "Status": status,
                "ExitCode": exit_code,
                "StartedAt": started_at,
            },
        });
        let (_, docker) = FakeDaemon::with(&container, Some(&relay)).await;
        let status_read = docker
            .self_update_status(Some(HANGAR))
            .await
            .expect("a status");

        assert_eq!(
            status_read.run,
            Some(expected),
            "{status} with {exit_code}, started at {started_at}, Hangar created at {created}"
        );
        assert_eq!(
            status_read.target,
            if running {
                Err(SelfUpdateUnavailable::InProgress)
            } else {
                Ok(target())
            }
        );
    }
}

#[tokio::test]
async fn says_hangar_runs_outside_a_container_when_its_hostname_names_none() {
    let (daemon, docker) = FakeDaemon::serve().await;

    for hostname in [Some(HANGAR), None] {
        assert_eq!(
            docker.self_update_status(hostname).await.expect("a status"),
            SelfUpdateStatus {
                target: Err(SelfUpdateUnavailable::NoContainer),
                run: None
            }
        );
    }

    assert_eq!(
        daemon.requests.lock().expect("no test panics").len(),
        1,
        "no hostname, no call"
    );
}

#[tokio::test]
async fn says_hangar_was_not_started_with_compose_when_a_label_is_missing() {
    for label in [
        "com.docker.compose.project",
        "com.docker.compose.service",
        "com.docker.compose.project.working_dir",
        "com.docker.compose.project.config_files",
    ] {
        let mut container = hangar();

        container["Config"]["Labels"]
            .as_object_mut()
            .expect("labels")
            .remove(label);

        let (daemon, docker) = FakeDaemon::with(&container, None).await;

        // The relay is not read: a daemon that fails to inspect it does not hide why Hangar cannot update itself.
        daemon.on(
            &format!("GET /containers/{RELAY}/json"),
            StatusCode::INTERNAL_SERVER_ERROR,
            &json!({ "message": "boom" }),
        );

        assert_eq!(
            docker
                .self_update_status(Some(HANGAR))
                .await
                .expect("a status"),
            SelfUpdateStatus {
                target: Err(SelfUpdateUnavailable::NoCompose),
                run: None
            },
            "{label}"
        );
    }
}

#[tokio::test]
async fn says_an_update_runs_while_its_relay_runs_and_not_once_it_ended() {
    let (_, running) = FakeDaemon::with(&hangar(), Some(&relay(true))).await;
    let (_, ended) = FakeDaemon::with(&hangar(), Some(&relay(false))).await;

    assert_eq!(
        running
            .self_update_status(Some(HANGAR))
            .await
            .expect("a status")
            .target,
        Err(SelfUpdateUnavailable::InProgress)
    );
    assert_eq!(
        ended
            .self_update_status(Some(HANGAR))
            .await
            .expect("a status")
            .target,
        Ok(target())
    );
}

#[tokio::test]
async fn passes_on_a_daemon_that_fails_instead_of_blaming_the_setup() {
    let (daemon, docker) = FakeDaemon::serve().await;

    daemon.on(
        &format!("GET /containers/{HANGAR}/json"),
        StatusCode::INTERNAL_SERVER_ERROR,
        &json!({ "message": "boom" }),
    );

    let error = docker
        .self_update_status(Some(HANGAR))
        .await
        .expect_err("the daemon's failure");

    assert!(matches!(error, DockerError::Daemon { .. }), "{error:?}");
}

#[tokio::test]
async fn starts_a_relay_from_the_running_image_that_pulls_then_recreates_hangar_alone() {
    let (daemon, docker) = FakeDaemon::with(&hangar(), None).await;

    assert_eq!(
        docker
            .start_self_update(Some(HANGAR))
            .await
            .expect("started"),
        target()
    );

    let changes = daemon.changes();
    let routes: Vec<String> = changes
        .iter()
        .map(|request| format!("{} {}", request.method, request.path))
        .collect();

    assert_eq!(
        routes,
        ["POST /containers/create", "POST /containers/relay-id/start"]
    );
    assert_eq!(changes[0].query.as_deref(), Some("name=hangar-self-update"));
    assert_eq!(
        changes[0].body,
        Some(json!({
            "Image": "sha256:current",
            "Entrypoint": [
                "sh",
                "-c",
                concat!(
                    r#"env -i PATH="$PATH" PWD="$PWD" docker compose "$@" pull "$SERVICE" && "#,
                    r#"env -i PATH="$PATH" PWD="$PWD" docker compose "$@" up -d --no-deps "$SERVICE""#,
                ),
                "sh",
                "-p",
                "hangar",
                "--project-directory",
                "/srv/hangar",
                "-f",
                "/srv/hangar/compose.yml",
                "-f",
                "/srv/shared/proxy.yml",
            ],
            "Cmd": [],
            "Env": ["SERVICE=hangar"],
            "WorkingDir": "/srv/hangar",
            "Healthcheck": { "Test": ["NONE"] },
            "HostConfig": {
                "Binds": [
                    "/run/docker.sock:/var/run/docker.sock",
                    "/srv/hangar:/srv/hangar",
                    "/srv/shared:/srv/shared",
                ],
            },
        }))
    );
}

/// The body of the relay `daemon` was asked to create.
fn created(daemon: &FakeDaemon) -> Value {
    daemon
        .changes()
        .into_iter()
        .find(|request| request.path == "/containers/create")
        .and_then(|request| request.body)
        .expect("the relay created")
}

#[tokio::test]
async fn runs_compose_as_by_hand_from_the_project_s_folder_with_path_and_pwd_alone() {
    let (daemon, docker) = FakeDaemon::with(&hangar(), None).await;

    docker
        .start_self_update(Some(HANGAR))
        .await
        .expect("started");

    // The relay's command, run here with what the relay would inherit, from the image and from a Hangar behind a
    // socket proxy, and a `docker` that writes down how compose was called.
    let entrypoint: Vec<String> =
        serde_json::from_value(created(&daemon)["Entrypoint"].clone()).expect("the entrypoint");
    let dir = tempfile::tempdir().expect("a folder");
    let log = dir.path().join("docker.log");
    let fake = dir.path().join("docker");

    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\necho \"args: $*\" >> '{}'\nenv | sort >> '{}'\n",
            log.display(),
            log.display()
        ),
    )
    .expect("written");
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).expect("executable");

    let path = format!(
        "{}:{}",
        dir.path().display(),
        std::env::var("PATH").expect("the tests have a PATH")
    );
    let status = std::process::Command::new(&entrypoint[0])
        .args(&entrypoint[1..])
        .current_dir(dir.path())
        .env_clear()
        .env("PATH", &path)
        .env("SERVICE", "hangar")
        .env("PUID", "1000")
        .env("DOCKER_HOST", "tcp://socket-proxy:2375")
        .env("HANGAR_DATA_DIR", "/app/data")
        .status()
        .expect("the script ran");

    assert!(status.success());

    let logged = std::fs::read_to_string(&log).expect("docker ran");
    let calls: Vec<&str> = logged
        .lines()
        .filter(|line| line.starts_with("args: "))
        .collect();

    assert_eq!(
        calls,
        [
            "args: compose -p hangar --project-directory /srv/hangar -f /srv/hangar/compose.yml -f /srv/shared/proxy.yml pull hangar",
            "args: compose -p hangar --project-directory /srv/hangar -f /srv/hangar/compose.yml -f /srv/shared/proxy.yml up -d --no-deps hangar",
        ]
    );

    // Compose reads the shell's variables over the project's `.env`: none of the relay's reaches it.
    for variable in ["SERVICE=", "PUID=", "DOCKER_HOST=", "HANGAR_DATA_DIR="] {
        assert!(
            !logged.contains(variable),
            "{variable} reached compose:\n{logged}"
        );
    }
    assert!(logged.contains(&format!("PATH={path}")), "{logged}");
    let folder = dir.path().canonicalize().expect("its path");

    assert!(
        logged.contains(&format!("PWD={}", folder.display())),
        "{logged}"
    );
}

#[tokio::test]
async fn starts_the_relay_without_the_healthcheck_of_hangar_s_image() {
    let (daemon, docker) = FakeDaemon::with(&hangar(), None).await;

    docker
        .start_self_update(Some(HANGAR))
        .await
        .expect("started");

    assert_eq!(created(&daemon)["Healthcheck"], json!({ "Test": ["NONE"] }));
}

#[tokio::test]
async fn mounts_the_daemon_s_own_socket_when_hangar_s_container_mounts_none() {
    let mut container = hangar();

    container["Mounts"] = Value::Null;

    let (daemon, docker) = FakeDaemon::with(&container, None).await;

    docker
        .start_self_update(Some(HANGAR))
        .await
        .expect("started");

    let create = &daemon.changes()[0];

    assert_eq!(
        create.body.as_ref().expect("a body")["HostConfig"]["Binds"][0],
        "/var/run/docker.sock:/var/run/docker.sock"
    );
}

#[tokio::test]
async fn clears_the_relay_a_previous_update_left_behind() {
    let (daemon, docker) = FakeDaemon::with(&hangar(), Some(&relay(false))).await;

    docker
        .start_self_update(Some(HANGAR))
        .await
        .expect("started");

    let routes: Vec<String> = daemon
        .changes()
        .iter()
        .map(|request| format!("{} {}", request.method, request.path))
        .collect();

    assert_eq!(
        routes,
        [
            "DELETE /containers/hangar-self-update",
            "POST /containers/create",
            "POST /containers/relay-id/start",
        ]
    );
}

#[tokio::test]
async fn removes_the_relay_left_behind_with_its_anonymous_volume() {
    let (daemon, docker) = FakeDaemon::with(&hangar(), Some(&relay(false))).await;

    docker
        .start_self_update(Some(HANGAR))
        .await
        .expect("started");

    let removed = daemon
        .changes()
        .into_iter()
        .find(|request| request.method == Method::DELETE)
        .expect("the relay removed");

    // The volume the image's `VOLUME /app/data` gives the relay, which outlives it otherwise.
    assert_eq!(removed.query.as_deref(), Some("v=true"));
}

#[tokio::test]
async fn refuses_a_second_update_while_the_first_one_still_runs() {
    let (daemon, docker) = FakeDaemon::with(&hangar(), Some(&relay(true))).await;
    let error = docker
        .start_self_update(Some(HANGAR))
        .await
        .expect_err("refused");

    assert_eq!(reason(error), SelfUpdateUnavailable::InProgress);
    assert!(daemon.changes().is_empty(), "{:?}", daemon.changes());
}

#[tokio::test]
async fn starts_nothing_for_hangar_outside_a_container_or_compose() {
    let mut container = hangar();

    container["Config"]["Labels"] = Value::Null;

    let (daemon, docker) = FakeDaemon::with(&container, None).await;

    assert_eq!(
        reason(
            docker
                .start_self_update(Some(HANGAR))
                .await
                .expect_err("no compose")
        ),
        SelfUpdateUnavailable::NoCompose
    );
    assert_eq!(
        reason(
            docker
                .start_self_update(Some("not-a-container"))
                .await
                .expect_err("no container")
        ),
        SelfUpdateUnavailable::NoContainer
    );
    assert!(daemon.changes().is_empty(), "{:?}", daemon.changes());
}

#[tokio::test]
async fn fails_when_the_daemon_refuses_the_relay() {
    let (daemon, docker) = FakeDaemon::with(&hangar(), None).await;

    daemon.on(
        "POST /containers/create",
        StatusCode::CONFLICT,
        &json!({ "message": "Conflict. The container name \"/hangar-self-update\" is already in use" }),
    );

    let error = docker
        .start_self_update(Some(HANGAR))
        .await
        .expect_err("refused");

    assert!(matches!(error, SelfUpdateError::Docker(_)), "{error:?}");
}
