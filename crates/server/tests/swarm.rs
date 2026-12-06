//! The swarm routes, served on port 0 and called with a session by the client of the contract: the swarm is read from a
//! fake daemon served on port 0 too, which answers each route as the test says and records what it was sent, and the
//! stacks run a fake `docker` first in the runtime's `PATH`.

#![cfg(unix)]

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::{Path, Query, State};
use axum::http::{Method, StatusCode, Uri, header::CONTENT_TYPE};
use axum::response::Response;
use axum::routing::get;
use cookie::Cookie;
use futures::StreamExt;
use hangar_api::Changes as _;
use hangar_api::Notifications as _;
use hangar_api::Store as _;
use hangar_api::Swarm as _;
use hangar_api::{
    Api, ApiClient, Change, ErrorCode, Follow, JoinRole, Limit, LogEvent, LogRead, NodeAction,
    NodeChange, NodeLabelChanges, NotificationEvent, NotificationLevel, NotificationMessage, Shown,
    StackDeployEvent, StackHealth, SwarmInit, SwarmJoin, SwarmView,
};
use hangar_core::{Docker, PasswordHash, Runtime};
use hangar_server::{App, Settings};
use http::header::{CACHE_CONTROL, COOKIE, ORIGIN, SET_COOKIE};
use quoll::Call as _;
use serde_json::{Value, json};

const URL: &str = "https://hangar.example.com";

/// How long a test waits for what it checks before it fails.
const PATIENCE: Duration = Duration::from_secs(30);

/// How many lines the log of a service holds: more than the 200 a log starts with.
const LOG_LINES: usize = 250;

/// A value of `.env.global`, which the output of a deploy never shows.
const SECRET: &str = "ghp_s3cr3t_value";

/// The fake `docker`: it logs its arguments, one call per line, and the value of `REGISTRY_TOKEN` it was given; prints
/// the secret, then the same progress line twice and another, as `docker stack deploy` does without a terminal; and fails
/// with code 1 when its last argument is the one `HANGAR_TEST_FAIL` names. It holds the one `HANGAR_TEST_HOLD` names, before
/// it prints anything, until the file `HANGAR_TEST_RELEASE` exists: its child's wait, not the test's.
const FAKE_DOCKER: &str = r#"#!/bin/sh
echo "$*" >> "$HANGAR_TEST_LOG"
for last in "$@"; do :; done
if [ "$last" = "${HANGAR_TEST_HOLD:-none}" ]; then
  while [ ! -e "$HANGAR_TEST_RELEASE" ]; do sleep 0.01; done
fi
echo "pulling with $REGISTRY_TOKEN"
echo "overall progress: 0 out of 1 tasks"
echo "overall progress: 0 out of 1 tasks"
echo "overall progress: 1 out of 1 tasks"
if [ "$last" = "${HANGAR_TEST_FAIL:-none}" ]; then echo "$last: no such image" >&2; exit 1; fi
"#;

/// A request the fake daemon got.
#[derive(Debug, Clone)]
struct Request {
    method: Method,
    path: String,
    body: Option<Value>,
}

/// A daemon that answers each `METHOD /path` as the test says, a 404 otherwise, records the requests, and never sends
/// an event.
#[derive(Debug, Default)]
struct FakeDaemon {
    answers: Mutex<HashMap<String, (StatusCode, Value)>>,
    /// How long each route waits before it answers: as a daemon that is slow, or that hangs.
    delays: Mutex<HashMap<String, Duration>>,
    requests: Mutex<Vec<Request>>,
    /// The `tail` each read of a service's log asked for.
    tails: Mutex<Vec<String>>,
}

impl FakeDaemon {
    /// Serves the daemon on port 0, a manager of a cluster of one node, `m1`, running a lone service `whoami`; the URL
    /// of `DOCKER_HOST`.
    async fn serve() -> (Arc<Self>, String) {
        let daemon = Arc::new(Self::default());

        daemon
            .on("GET /info", &Self::manager())
            .on(
                "GET /nodes",
                &json!([{
                    "ID": "m1",
                    "Version": { "Index": 3 },
                    "Spec": { "Role": "manager", "Availability": "active" },
                    "Description": { "Hostname": "nas" },
                    "Status": { "State": "ready" },
                    "ManagerStatus": { "Leader": true },
                }]),
            )
            .on(
                "GET /services",
                &json!([{
                    "ID": "s1",
                    "Spec": { "Name": "whoami" },
                    "ServiceStatus": { "RunningTasks": 1, "DesiredTasks": 1 },
                }]),
            )
            .on(
                "GET /tasks",
                &json!([{ "ID": "t1", "ServiceID": "s1", "NodeID": "m1", "Slot": 1, "Status": { "State": "running" } }]),
            )
            .on("GET /containers/json", &json!([]));

        let router = axum::Router::new()
            .route("/v1.44/events", get(futures::future::pending::<()>))
            .route("/v1.44/services/{id}/logs", get(Self::service_logs))
            .fallback(Self::answer)
            .with_state(Arc::clone(&daemon));
        let url = quoll::test::spawn(router).await;

        (daemon, url.replace("http://", "tcp://"))
    }

    /// `GET /info` of a manager.
    fn manager() -> Value {
        json!({
            "Swarm": {
                "LocalNodeState": "active",
                "ControlAvailable": true,
                "NodeID": "m1",
                "Cluster": { "ID": "c1" },
            },
        })
    }

    /// Answers `route` with `body`.
    fn on(&self, route: &str, body: &Value) -> &Self {
        self.answer_with(route, StatusCode::OK, body)
    }

    /// Answers `route` with `status` and `body`.
    fn answer_with(&self, route: &str, status: StatusCode, body: &Value) -> &Self {
        self.answers
            .lock()
            .expect("no test panics with the lock")
            .insert(route.to_owned(), (status, body.clone()));
        self
    }

    /// Makes `route` wait `delay` before it answers.
    fn delay(&self, route: &str, delay: Duration) {
        self.delays
            .lock()
            .expect("no test panics with the lock")
            .insert(route.to_owned(), delay);
    }

    /// Makes `route` never answer.
    fn hang(&self, route: &str) {
        self.delay(route, Duration::MAX);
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

    /// The last `tail` lines of the log of `whoami`'s one task, each with its context, then the end, as the service
    /// went away: the whole log for a `tail` that is not a number, as the daemon reads it.
    async fn service_logs(
        State(daemon): State<Arc<Self>>,
        Path(_): Path<String>,
        Query(query): Query<HashMap<String, String>>,
    ) -> Response {
        let tail = query.get("tail").cloned().unwrap_or_default();
        let count = tail.parse().unwrap_or(LOG_LINES).min(LOG_LINES);
        let lines: String = (LOG_LINES - count + 1..=LOG_LINES)
            .map(|number| {
                format!("2026-11-28T10:00:00.000Z com.docker.swarm.task.id=t1 line {number}\n")
            })
            .collect();

        daemon
            .tails
            .lock()
            .expect("no test panics with the lock")
            .push(tail);

        Response::builder()
            .header(CONTENT_TYPE, "application/vnd.docker.raw-stream")
            .body(Body::from(lines))
            .expect("a response")
    }

    /// The `tail` each read of a service's log asked for.
    fn tails(&self) -> Vec<String> {
        self.tails
            .lock()
            .expect("no test panics with the lock")
            .clone()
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
                path,
                body: serde_json::from_slice(&body).ok(),
            });

        let delay = daemon
            .delays
            .lock()
            .expect("no test panics with the lock")
            .get(&route)
            .copied();

        if let Some(delay) = delay {
            tokio::time::sleep(delay).await;
        }

        let (status, body) = daemon
            .answers
            .lock()
            .expect("no test panics with the lock")
            .get(&route)
            .cloned()
            .unwrap_or_else(|| (StatusCode::NOT_FOUND, json!({ "message": route })));

        Response::builder()
            .status(status)
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .expect("a response")
    }
}

/// A data directory with a store of three apps: `alpha` installed with a `compose.swarm.yml`, `beta` installed without
/// one, `gamma` with one but not installed; the fake `docker`, and the log of its calls.
struct Fixture {
    dir: tempfile::TempDir,
    data: PathBuf,
    log: PathBuf,
    release: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let data = dir.path().join("data");
        let store = data.join("app-store");
        let bin = dir.path().join("bin");

        fs::create_dir_all(store.join(".git")).expect("created");
        fs::create_dir_all(store.join("config")).expect("created");
        fs::create_dir_all(data.join("app-installed")).expect("created");

        for (app, swarm, installed) in [
            ("alpha", true, true),
            ("beta", false, true),
            ("gamma", true, false),
        ] {
            let folder = store.join("store").join(app);

            fs::create_dir_all(&folder).expect("created");
            fs::write(
                folder.join("compose.yml"),
                "services:\n  web:\n    image: nginx\n",
            )
            .expect("written");

            if swarm {
                fs::write(folder.join("compose.swarm.yml"), "services: {}\n").expect("written");
            }

            if installed {
                std::os::unix::fs::symlink(&folder, data.join("app-installed").join(app))
                    .expect("linked");
            }
        }

        let hash = PasswordHash::new("correct horse").expect("hashed");

        fs::write(
            store.join("config/hangar.yml"),
            format!(
                "categories:\n  - {{ name: Apps, color: blue, stacks: [alpha, beta, gamma] }}\nusers:\n  - {{ name: \
                 Ana, email: ana@example.com, passwordHash: '{hash}' }}\n"
            ),
        )
        .expect("written");
        fs::write(
            data.join(".env.global"),
            format!("REGISTRY_TOKEN={SECRET}\n"),
        )
        .expect("written");
        fs::create_dir_all(&bin).expect("created");
        fs::write(bin.join("docker"), FAKE_DOCKER).expect("written");
        fs::set_permissions(bin.join("docker"), fs::Permissions::from_mode(0o755))
            .expect("made executable");

        Self {
            log: dir.path().join("docker.log"),
            release: dir.path().join("release"),
            dir,
            data,
        }
    }

    /// The calls of the fake `docker`, one per line.
    fn docker_calls(&self) -> Vec<String> {
        fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// Lets the app the fake `docker` holds go on.
    fn release(&self) {
        fs::write(&self.release, "").expect("written");
    }

    /// Serves the server on port 0, on the daemon of `docker_host`, its `docker` the fake one, failing on `fail`; and
    /// gives the client of the contract, with Ana's session.
    async fn serve(&self, docker_host: &str, fail: &str) -> ApiClient {
        self.serve_holding(docker_host, fail, "none").await
    }

    /// [`serve`](Self::serve), the fake `docker` holding `hold` until [`release`](Self::release).
    async fn serve_holding(&self, docker_host: &str, fail: &str, hold: &str) -> ApiClient {
        let (url, cookie) = self.start(docker_host, fail, hold).await;

        quoll::client::builder()
            .with(quoll::client::on_request(move |request, _| {
                let headers = request.headers_mut();

                headers.insert(COOKIE, cookie.parse().expect("a header's value"));
                headers.insert(ORIGIN, URL.parse().expect("a header's value"));
            }))
            .build::<Api>(&url)
            .expect("a client")
    }

    /// Serves the server as [`serve_holding`](Self::serve_holding) does; its URL and Ana's session, as `Cookie` sends
    /// it.
    async fn start(&self, docker_host: &str, fail: &str, hold: &str) -> (String, String) {
        let data = self.data.to_str().expect("UTF-8").to_owned();
        let settings = Settings::read(|name| match name {
            "HANGAR_DATA_DIR" => Some(data.clone()),
            "HANGAR_STORE_URL" => Some("https://example.com/store.git".to_owned()),
            "DOMAIN" => Some("example.com".to_owned()),
            "HANGAR_URL" => Some(URL.to_owned()),
            "HANGAR_SECRET" => Some("0123456789abcdef0123456789abcdef".to_owned()),
            _ => None,
        })
        .expect("the settings are valid");
        let path = std::env::var("PATH").unwrap_or_default();
        let bin = self.dir.path().join("bin");
        let runtime = Runtime::new().envs([
            ("PATH", format!("{}:{path}", bin.display())),
            ("HANGAR_TEST_LOG", self.log.display().to_string()),
            ("HANGAR_TEST_FAIL", fail.to_owned()),
            ("HANGAR_TEST_HOLD", hold.to_owned()),
            ("HANGAR_TEST_RELEASE", self.release.display().to_string()),
        ]);
        let docker = Docker::with_host(docker_host).expect("a client");
        let app = App::with_runtime(&settings, runtime, docker).await;
        let router = hangar_server::server(&settings)
            .into_router(hangar_server::router(app).expect("the tools are named"));
        let url = quoll::test::spawn(router).await;
        let login = reqwest::Client::new()
            .post(format!("{url}/api/auth/login"))
            .header(ORIGIN, URL)
            .json(&json!({ "email": "ana@example.com", "password": "correct horse" }))
            .send()
            .await
            .expect("the server answers");
        let set_cookie = login
            .headers()
            .get(SET_COOKIE)
            .expect("the session's cookie")
            .to_str()
            .expect("text");
        let cookie = Cookie::parse(set_cookie).expect("a cookie");

        (url, format!("{}={}", cookie.name(), cookie.value()))
    }
}

/// The code of a problem the server answered.
fn code(error: &quoll::Error) -> ErrorCode {
    ErrorCode::read(error).unwrap_or_else(|| panic!("a problem of the server's: {error:?}"))
}

/// Once the notifications that `notifications` follows file one that says `message`.
async fn notified(
    notifications: &mut (impl futures::Stream<Item = quoll::Result<NotificationEvent>> + Unpin),
    message: &NotificationMessage,
) -> hangar_api::Notification {
    tokio::time::timeout(PATIENCE, async {
        while let Some(event) = notifications.next().await {
            if let NotificationEvent::Filed { notification } = event.expect("an event")
                && notification.message == *message
            {
                return notification;
            }
        }

        panic!("the notifications ended before {message:?}");
    })
    .await
    .expect("the notification comes")
}

/// The events of a deploy, to its end.
async fn deploy(api: &ApiClient, stack: &str) -> Vec<StackDeployEvent> {
    let events = api.swarm().deploy(stack).await.expect("a deploy");

    tokio::time::timeout(
        PATIENCE,
        events.map(|event| event.expect("an event")).collect(),
    )
    .await
    .expect("the deploy ends")
}

#[tokio::test]
async fn lists_the_stacks_with_the_installed_swarm_apps_none_runs_yet() {
    let fixture = Fixture::new();
    let (_daemon, docker_host) = FakeDaemon::serve().await;
    let api = fixture.serve(&docker_host, "none").await;

    let SwarmView::Manager(cluster) = api.swarm().view().await.expect("the swarm").value else {
        panic!("a manager's view");
    };
    let stacks: Vec<(&str, StackHealth, bool)> = cluster
        .stacks
        .iter()
        .map(|stack| (stack.name.as_str(), stack.health, stack.manageable))
        .collect();

    assert_eq!(cluster.nodes[0].hostname, "nas");
    assert_eq!(cluster.nodes[0].actions, [NodeAction::Drain]);
    assert_eq!(cluster.fault_tolerance, 0);
    assert_eq!(
        stacks,
        [
            ("alpha", StackHealth::Undeployed, true),
            ("whoami", StackHealth::Running, false)
        ]
    );
}

#[tokio::test]
async fn answers_a_swarm_the_daemon_refuses_to_read_in_its_words_and_a_daemon_out_of_reach_with_a_503()
 {
    let fixture = Fixture::new();
    let (daemon, docker_host) = FakeDaemon::serve().await;

    daemon.answer_with(
        "GET /nodes",
        StatusCode::SERVICE_UNAVAILABLE,
        &json!({ "message": "rpc error: code = Unknown desc = The swarm does not have a leader" }),
    );

    let refused = fixture
        .serve(&docker_host, "none")
        .await
        .swarm()
        .view()
        .await
        .expect_err("refused");

    assert_eq!(refused.status(), Some(StatusCode::CONFLICT));
    assert_eq!(
        code(&refused),
        ErrorCode::DaemonRefused {
            message: "rpc error: code = Unknown desc = The swarm does not have a leader".to_owned()
        }
    );

    let unreachable = fixture
        .serve("tcp://127.0.0.1:9", "none")
        .await
        .swarm()
        .view()
        .await
        .expect_err("unavailable");

    assert_eq!(unreachable.status(), Some(StatusCode::SERVICE_UNAVAILABLE));
    assert_eq!(code(&unreachable), ErrorCode::DockerUnavailable);
}

#[tokio::test]
async fn tells_a_node_in_no_swarm_and_creates_one() {
    let fixture = Fixture::new();
    let (daemon, docker_host) = FakeDaemon::serve().await;

    daemon
        .on(
            "GET /info",
            &json!({ "Swarm": { "LocalNodeState": "inactive" } }),
        )
        .on("POST /swarm/init", &json!("m1"));

    let api = fixture.serve(&docker_host, "none").await;

    assert_eq!(
        api.swarm().view().await.expect("the swarm").value,
        SwarmView::Inactive
    );

    let refused = api
        .swarm()
        .init(&SwarmInit {
            advertise_address: Some("eth0; rm -rf /".to_owned()),
        })
        .await
        .expect_err("not an address");

    api.swarm()
        .init(&SwarmInit {
            advertise_address: Some(" 192.168.1.10 ".to_owned()),
        })
        .await
        .expect("the swarm is created");

    let [init] = daemon.changes().try_into().expect("one change");

    assert!(matches!(code(&refused), ErrorCode::InvalidAddress { .. }));
    assert_eq!(
        init.body,
        Some(json!({ "ListenAddr": "0.0.0.0:2377", "AdvertiseAddr": "192.168.1.10" }))
    );
}

#[tokio::test]
async fn refuses_a_token_that_is_none_and_takes_the_token_out_of_the_daemon_s_words() {
    let fixture = Fixture::new();
    let (daemon, docker_host) = FakeDaemon::serve().await;
    let token = "SWMTKN-1-abcdef0123456789";

    daemon.answer_with(
        "POST /swarm/join",
        StatusCode::INTERNAL_SERVER_ERROR,
        &json!({ "message": format!("invalid join token {token}") }),
    );

    let api = fixture.serve(&docker_host, "none").await;
    let join = |token: &str| SwarmJoin {
        manager_address: "10.0.0.1:2377".to_owned(),
        token: token.to_owned(),
        advertise_address: None,
    };

    let invalid = api
        .swarm()
        .join(&join("not-a-token"))
        .await
        .expect_err("not a token");
    let refused = api
        .swarm()
        .join(&join(token))
        .await
        .expect_err("the daemon refuses it");

    assert_eq!(code(&invalid), ErrorCode::InvalidToken);
    assert_eq!(
        code(&refused),
        ErrorCode::DaemonRefused {
            message: "invalid join token ***".to_owned()
        }
    );
    assert_eq!(
        daemon.changes().len(),
        1,
        "the invalid token reached no daemon"
    );
}

#[tokio::test]
async fn refuses_to_demote_the_last_manager_and_relabels_a_node() {
    let fixture = Fixture::new();
    let (daemon, docker_host) = FakeDaemon::serve().await;

    daemon.on("POST /nodes/m1/update", &json!(null));

    let api = fixture.serve(&docker_host, "none").await;

    let refused = api
        .swarm()
        .change_node(
            "m1",
            &NodeChange {
                action: NodeAction::Demote,
            },
        )
        .await
        .expect_err("the last manager");
    let invalid = api
        .swarm()
        .change_labels(
            "m1",
            &NodeLabelChanges {
                set: [("gpu type".to_owned(), "nvidia".to_owned())].into(),
                remove: Vec::new(),
            },
        )
        .await
        .expect_err("no key a constraint names");

    api.swarm()
        .change_labels(
            "m1",
            &NodeLabelChanges {
                set: [("gpu".to_owned(), "nvidia".to_owned())].into(),
                remove: Vec::new(),
            },
        )
        .await
        .expect("relabelled");

    let [relabel] = daemon.changes().try_into().expect("one change");

    assert_eq!(
        code(&refused),
        ErrorCode::LastManager {
            node: "m1".to_owned()
        }
    );
    assert_eq!(
        code(&invalid),
        ErrorCode::InvalidLabelKey {
            key: "gpu type".to_owned()
        }
    );
    assert_eq!(
        relabel.body.expect("a spec")["Labels"],
        json!({ "gpu": "nvidia" })
    );
}

#[tokio::test]
async fn rotates_a_token_with_the_swarm_s_spec_unchanged() {
    let fixture = Fixture::new();
    let (daemon, docker_host) = FakeDaemon::serve().await;
    let spec = json!({ "Name": "default" });

    daemon
        .on(
            "GET /swarm",
            &json!({ "Version": { "Index": 9 }, "Spec": spec, "JoinTokens": { "Worker": "w", "Manager": "m" } }),
        )
        .on("POST /swarm/update", &json!(null));

    let api = fixture.serve(&docker_host, "none").await;

    api.swarm()
        .rotate_token(JoinRole::Worker)
        .await
        .expect("rotated");

    let [update] = daemon.changes().try_into().expect("one change");

    assert_eq!(update.path, "/swarm/update");
    assert_eq!(update.body, Some(spec));
}

#[tokio::test]
async fn deploys_a_stack_its_output_masked_and_its_repeats_left_out_then_notifies_it() {
    let fixture = Fixture::new();
    let (_daemon, docker_host) = FakeDaemon::serve().await;
    let api = fixture.serve(&docker_host, "none").await;

    let events = deploy(&api, "alpha").await;
    let lines: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            StackDeployEvent::Line { line } => Some(line.as_str()),
            StackDeployEvent::Started { .. } | StackDeployEvent::End { .. } => None,
        })
        .collect();
    let notifications = api.notifications().list().await.expect("the notifications");
    let installed = fixture.data.join("app-installed/alpha");

    assert_eq!(
        events.first(),
        Some(&StackDeployEvent::Started {
            command_line:
                "docker stack deploy -c compose.yml -c compose.swarm.yml --detach=false alpha"
                    .to_owned()
        })
    );
    assert_eq!(
        lines,
        [
            "pulling with ***",
            "overall progress: 0 out of 1 tasks",
            "overall progress: 1 out of 1 tasks"
        ]
    );
    assert_eq!(events.last(), Some(&StackDeployEvent::End { error: None }));
    assert_eq!(
        fixture.docker_calls(),
        [format!(
            "stack deploy -c {} -c {} --detach=false alpha",
            installed.join("compose.yml").display(),
            installed.join("compose.swarm.yml").display()
        )]
    );
    assert_eq!(
        notifications.notifications[0].message,
        NotificationMessage::StackDeployed {
            stack: "alpha".to_owned()
        }
    );
}

#[tokio::test]
async fn ends_a_deploy_that_failed_with_its_code_and_notifies_it() {
    let fixture = Fixture::new();
    let (_daemon, docker_host) = FakeDaemon::serve().await;
    let api = fixture.serve(&docker_host, "alpha").await;

    let events = deploy(&api, "alpha").await;
    let Some(StackDeployEvent::End { error: Some(error) }) = events.last() else {
        panic!("a failed end: {events:?}");
    };
    let notifications = api.notifications().list().await.expect("the notifications");

    assert_eq!(
        error.code,
        ErrorCode::DeployFailed {
            stack: "alpha".to_owned()
        }
    );
    assert_eq!(
        notifications.notifications[0].message,
        NotificationMessage::StackDeployFailed {
            stack: "alpha".to_owned()
        }
    );
}

#[tokio::test]
async fn refuses_the_stack_of_an_app_not_installed_with_a_compose_swarm_yml() {
    let fixture = Fixture::new();
    let (_daemon, docker_host) = FakeDaemon::serve().await;
    let api = fixture.serve(&docker_host, "none").await;

    for stack in ["beta", "gamma", "whoami"] {
        let deploy = api
            .swarm()
            .deploy(stack)
            .await
            .expect_err("not a swarm app");
        let remove = api
            .swarm()
            .remove(stack)
            .await
            .expect_err("not a swarm app");

        assert_eq!(
            code(&deploy),
            ErrorCode::NotSwarmApp {
                stack: stack.to_owned()
            }
        );
        assert_eq!(code(&remove), code(&deploy));
    }

    assert!(fixture.docker_calls().is_empty());
}

#[tokio::test]
async fn removes_a_stack_and_an_uninstalled_app_s_stack_after_its_compose_project() {
    let fixture = Fixture::new();
    let (daemon, docker_host) = FakeDaemon::serve().await;

    daemon.on(
        "GET /services",
        &json!([{
            "ID": "s2",
            "Spec": { "Name": "alpha_web", "Labels": { "com.docker.stack.namespace": "alpha" } },
            "ServiceStatus": { "RunningTasks": 0, "DesiredTasks": 1 },
        }]),
    );

    let api = fixture.serve(&docker_host, "none").await;

    api.swarm().remove("alpha").await.expect("removed");
    api.store().uninstall("alpha").await.expect("uninstalled");

    let calls = fixture.docker_calls();

    assert_eq!(calls.len(), 3, "{calls:?}");
    assert_eq!(calls[0], "stack rm alpha");
    assert!(
        calls[1].starts_with("compose ") && calls[1].ends_with(" down"),
        "{calls:?}"
    );
    assert_eq!(calls[2], "stack rm alpha");
}

#[tokio::test]
async fn removes_on_an_uninstall_a_stack_deployed_outside_hangar_since_the_swarm_was_read() {
    let fixture = Fixture::new();
    let (daemon, docker_host) = FakeDaemon::serve().await;
    let api = fixture.serve(&docker_host, "none").await;

    // Kept, and fresh for 10 s: alpha runs in no stack.
    api.swarm().view().await.expect("the swarm");
    daemon.on(
        "GET /services",
        &json!([{
            "ID": "s2",
            "Spec": { "Name": "alpha_web", "Labels": { "com.docker.stack.namespace": "alpha" } },
            "ServiceStatus": { "RunningTasks": 1, "DesiredTasks": 1 },
        }]),
    );
    api.store().uninstall("alpha").await.expect("uninstalled");

    let calls = fixture.docker_calls();

    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(calls[0].ends_with(" down"), "{calls:?}");
    assert_eq!(calls[1], "stack rm alpha");
}

#[tokio::test]
async fn removes_no_stack_on_an_uninstall_once_it_was_removed_outside_hangar() {
    let fixture = Fixture::new();
    let (daemon, docker_host) = FakeDaemon::serve().await;

    daemon.on(
        "GET /services",
        &json!([{
            "ID": "s2",
            "Spec": { "Name": "alpha_web", "Labels": { "com.docker.stack.namespace": "alpha" } },
            "ServiceStatus": { "RunningTasks": 1, "DesiredTasks": 1 },
        }]),
    );

    let api = fixture.serve(&docker_host, "none").await;

    // Kept, and fresh for 10 s: alpha runs in a stack.
    api.swarm().view().await.expect("the swarm");
    daemon.on("GET /services", &json!([]));
    api.store().uninstall("alpha").await.expect("uninstalled");

    let calls = fixture.docker_calls();

    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(calls[0].ends_with(" down"), "{calls:?}");
}

/// Uninstalls `alpha`, which runs in a stack, while the daemon hangs on its info, after a read of the swarm when
/// `is_kept`: the uninstall ends at the client's deadline, 30 s, not after its retries, removes no stack, and notifies
/// that it may be left.
async fn uninstall_while_the_daemon_hangs(is_kept: bool) {
    let fixture = Fixture::new();
    let (daemon, docker_host) = FakeDaemon::serve().await;

    daemon.on(
        "GET /services",
        &json!([{
            "ID": "s2",
            "Spec": { "Name": "alpha_web", "Labels": { "com.docker.stack.namespace": "alpha" } },
            "ServiceStatus": { "RunningTasks": 1, "DesiredTasks": 1 },
        }]),
    );

    let api = fixture.serve(&docker_host, "none").await;

    if is_kept {
        api.swarm().view().await.expect("the swarm");
    }

    daemon.hang("GET /info");

    let uninstalled = tokio::time::timeout(Duration::from_secs(45), api.store().uninstall("alpha"))
        .await
        .expect("within the client's deadline")
        .expect("uninstalled");
    let notifications = api.notifications().list().await.expect("the notifications");
    let calls = fixture.docker_calls();

    assert!(!uninstalled.installed);
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(calls[0].ends_with(" down"), "{calls:?}");
    assert_eq!(
        notifications.notifications[0].message,
        NotificationMessage::StackMaybeLeft {
            stack: "alpha".to_owned()
        }
    );
}

#[tokio::test]
async fn notifies_a_stack_maybe_left_when_the_daemon_hangs_on_an_uninstall_with_a_view_kept() {
    uninstall_while_the_daemon_hangs(true).await;
}

#[tokio::test]
async fn notifies_a_stack_maybe_left_when_the_daemon_hangs_on_an_uninstall_with_nothing_kept() {
    uninstall_while_the_daemon_hangs(false).await;
}

#[tokio::test]
async fn removes_on_an_uninstall_the_stack_of_a_daemon_slower_than_a_settle_s_wait() {
    let fixture = Fixture::new();
    let (daemon, docker_host) = FakeDaemon::serve().await;

    daemon.on(
        "GET /services",
        &json!([{
            "ID": "s2",
            "Spec": { "Name": "alpha_web", "Labels": { "com.docker.stack.namespace": "alpha" } },
        }]),
    );

    let api = fixture.serve(&docker_host, "none").await;

    // Past the 5 s a settle waits, within the client's deadline.
    daemon.delay("GET /services", Duration::from_secs(6));

    api.store().uninstall("alpha").await.expect("uninstalled");

    let notifications = api.notifications().list().await.expect("the notifications");

    assert_eq!(fixture.docker_calls()[1], "stack rm alpha");
    assert!(
        notifications.notifications.is_empty(),
        "{:?}",
        notifications.notifications
    );
}

#[tokio::test]
async fn notifies_a_stack_maybe_left_on_an_uninstall_on_a_manager_locked_by_autolock() {
    let fixture = Fixture::new();
    let (daemon, docker_host) = FakeDaemon::serve().await;

    daemon.on(
        "GET /services",
        &json!([{
            "ID": "s2",
            "Spec": { "Name": "alpha_web", "Labels": { "com.docker.stack.namespace": "alpha" } },
        }]),
    );

    let api = fixture.serve(&docker_host, "none").await;

    daemon.on(
        "GET /info",
        &json!({ "Swarm": { "LocalNodeState": "locked" } }),
    );

    let uninstalled = api.store().uninstall("alpha").await.expect("uninstalled");
    let notifications = api.notifications().list().await.expect("the notifications");
    let calls = fixture.docker_calls();

    assert!(!uninstalled.installed);
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(
        notifications.notifications[0].message,
        NotificationMessage::StackMaybeLeft {
            stack: "alpha".to_owned()
        }
    );
}

#[tokio::test]
async fn notifies_no_stack_on_an_uninstall_the_daemon_fails_of_an_app_with_no_compose_swarm_yml() {
    let fixture = Fixture::new();
    let (daemon, docker_host) = FakeDaemon::serve().await;
    let api = fixture.serve(&docker_host, "none").await;

    daemon.answer_with(
        "GET /info",
        StatusCode::INTERNAL_SERVER_ERROR,
        &json!({ "message": "the daemon fails" }),
    );

    let uninstalled = api.store().uninstall("beta").await.expect("uninstalled");
    let notifications = api.notifications().list().await.expect("the notifications");

    assert!(!uninstalled.installed);
    assert!(
        notifications.notifications.is_empty(),
        "{:?}",
        notifications.notifications
    );
}

#[tokio::test]
async fn lists_a_stack_s_tasks_and_refuses_the_logs_of_a_service_it_does_not_have() {
    let fixture = Fixture::new();
    let (_daemon, docker_host) = FakeDaemon::serve().await;
    let api = fixture.serve(&docker_host, "none").await;

    let tasks = api.swarm().tasks("whoami").await.expect("the tasks");
    let unknown = api
        .swarm()
        .service_logs("whoami", "absent", &LogRead::default())
        .await
        .expect_err("no such service");

    assert_eq!(tasks[0].name, "whoami.1");
    assert_eq!(tasks[0].node, "nas");
    assert_eq!(
        code(&unknown),
        ErrorCode::UnknownService {
            stack: "whoami".to_owned(),
            service: "absent".to_owned()
        }
    );
}

/// The lines `numbers` of the log of `whoami`, labelled with its task and node, then its end.
fn service_log_events(numbers: std::ops::RangeInclusive<usize>) -> Vec<LogEvent> {
    numbers
        .map(|number| LogEvent::Line {
            line: format!("2026-11-28T10:00:00.000Z whoami.1@nas | line {number}"),
        })
        .chain([LogEvent::End])
        .collect()
}

#[tokio::test]
async fn follows_the_log_of_a_service_from_its_last_200_lines_or_from_the_tail_asked() {
    let fixture = Fixture::new();
    let (daemon, docker_host) = FakeDaemon::serve().await;
    let api = fixture.serve(&docker_host, "none").await;
    let mut logs = Vec::new();

    for read in [
        LogRead::default(),
        LogRead {
            tail: Limit::new(3),
        },
    ] {
        let events: Vec<LogEvent> = api
            .swarm()
            .service_logs("whoami", "whoami", &read)
            .await
            .expect("the log")
            .map(|event| event.expect("an event"))
            .collect()
            .await;

        logs.push(events);
    }

    assert_eq!(
        logs,
        [
            service_log_events(LOG_LINES - 199..=LOG_LINES),
            service_log_events(LOG_LINES - 2..=LOG_LINES)
        ]
    );
    assert_eq!(daemon.tails(), ["200", "3"]);
}

#[tokio::test]
async fn answers_400_for_the_log_of_a_service_from_a_tail_not_from_1_to_200() {
    let fixture = Fixture::new();
    let (daemon, docker_host) = FakeDaemon::serve().await;
    let (url, cookie) = fixture.start(&docker_host, "none", "none").await;

    for (tail, why) in [
        ("0", "expected a number from 1 to 200, not 0"),
        ("201", "expected a number from 1 to 200, not 201"),
        ("all", "invalid digit found in string"),
        ("-5", "invalid digit found in string"),
    ] {
        let response = reqwest::Client::new()
            .get(format!(
                "{url}/api/docker/swarm/stacks/whoami/services/whoami/logs?tail={tail}"
            ))
            .header(COOKIE, &cookie)
            .send()
            .await
            .expect("the server answers");

        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{tail}");
        assert_eq!(
            response.headers()[CONTENT_TYPE],
            "application/problem+json",
            "{tail}"
        );
        assert_eq!(
            response.json::<Value>().await.expect("JSON"),
            json!({
                "type": "about:blank",
                "title": "Bad Request",
                "status": 400,
                "detail": format!("the query is not valid: {why}"),
            }),
            "{tail}"
        );
    }

    assert_eq!(daemon.tails(), Vec::<String>::new());
}

#[tokio::test]
async fn goes_on_with_a_deploy_whose_stream_was_dropped_and_holds_its_stack_until_its_end() {
    let fixture = Fixture::new();
    let (_daemon, docker_host) = FakeDaemon::serve().await;
    let api = fixture.serve_holding(&docker_host, "none", "alpha").await;
    let mut notifications = api
        .notifications()
        .events(None, None)
        .await
        .expect("the notifications");
    let mut events = api.swarm().deploy("alpha").await.expect("a deploy");

    assert!(matches!(
        events.next().await,
        Some(Ok(StackDeployEvent::Started { .. }))
    ));

    let busy = api
        .swarm()
        .deploy("alpha")
        .await
        .expect_err("the first deploy holds alpha");
    let uninstall = api
        .store()
        .uninstall("alpha")
        .await
        .expect_err("the deploy holds alpha");
    let busy_code = ErrorCode::AppBusy {
        app: "alpha".to_owned(),
    };

    assert_eq!(code(&busy), busy_code);
    assert_eq!(code(&uninstall), busy_code);

    // The page left: the deploy goes on, and tells its end all the same.
    drop(events);
    fixture.release();

    let deployed = notified(
        &mut notifications,
        &NotificationMessage::StackDeployed {
            stack: "alpha".to_owned(),
        },
    )
    .await;

    assert_eq!(deployed.level, NotificationLevel::Success);
    assert_eq!(
        deploy(&api, "alpha").await.last(),
        Some(&StackDeployEvent::End { error: None }),
        "the stack is released"
    );
    assert!(
        !api.store()
            .uninstall("alpha")
            .await
            .expect("the stack is released")
            .installed
    );
}

#[tokio::test]
async fn uninstalls_an_app_whose_stack_could_not_be_removed_and_says_so() {
    let fixture = Fixture::new();
    let (daemon, docker_host) = FakeDaemon::serve().await;

    daemon.on(
        "GET /services",
        &json!([{
            "ID": "s2",
            "Spec": { "Name": "alpha_web", "Labels": { "com.docker.stack.namespace": "alpha" } },
        }]),
    );

    let api = fixture.serve(&docker_host, "alpha").await;

    let uninstalled = api.store().uninstall("alpha").await.expect("uninstalled");
    let notifications = api.notifications().list().await.expect("the notifications");
    let calls = fixture.docker_calls();

    assert!(!uninstalled.installed);
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(calls[0].ends_with(" down"), "{calls:?}");
    assert_eq!(calls[1], "stack rm alpha");
    assert_eq!(
        notifications.notifications[0].level,
        NotificationLevel::Warning
    );
    assert_eq!(
        notifications.notifications[0].message,
        NotificationMessage::StackLeftover {
            stack: "alpha".to_owned()
        }
    );
}

#[tokio::test]
async fn removes_no_stack_on_an_uninstall_on_a_worker_or_outside_a_swarm() {
    for info in [
        json!({ "Swarm": { "LocalNodeState": "active", "ControlAvailable": false } }),
        json!({ "Swarm": { "LocalNodeState": "inactive" } }),
    ] {
        let fixture = Fixture::new();
        let (daemon, docker_host) = FakeDaemon::serve().await;

        daemon.on("GET /info", &info).on(
            "GET /services",
            &json!([{
                "ID": "s2",
                "Spec": { "Name": "alpha_web", "Labels": { "com.docker.stack.namespace": "alpha" } },
            }]),
        );

        let api = fixture.serve(&docker_host, "none").await;

        api.store().uninstall("alpha").await.expect("uninstalled");

        let calls = fixture.docker_calls();

        assert_eq!(calls.len(), 1, "{info}: {calls:?}");
        assert!(calls[0].ends_with(" down"), "{calls:?}");
    }
}

#[tokio::test]
async fn gives_the_join_commands_never_to_be_stored() {
    let fixture = Fixture::new();
    let (daemon, docker_host) = FakeDaemon::serve().await;

    daemon.on(
        "GET /swarm",
        &json!({ "Version": { "Index": 9 }, "Spec": {}, "JoinTokens": { "Worker": "SWMTKN-w", "Manager": "SWMTKN-m" } }),
    );

    let api = fixture.serve(&docker_host, "none").await;

    let response = api
        .swarm()
        .join_commands()
        .response()
        .await
        .expect("an answer");

    assert_eq!(response.headers()[CACHE_CONTROL], "no-store");

    let commands = response.into_value().expect("the commands");

    assert!(
        commands
            .worker
            .starts_with("docker swarm join --token SWMTKN-w ")
    );
}

/// The next change of the swarm that `changes` tells, within [`PATIENCE`]: the stream tells the other values too.
async fn swarm_change(changes: &mut quoll::Events<Change>) -> Change {
    tokio::time::timeout(PATIENCE, async {
        loop {
            let change = changes
                .next()
                .await
                .expect("the stream goes on")
                .expect("a change");

            if change.shown == Shown::Swarm {
                return change;
            }
        }
    })
    .await
    .expect("a change of the swarm")
}

#[tokio::test]
async fn tells_the_swarm_at_the_version_of_the_next_read_when_an_app_that_runs_in_it_is_installed()
{
    let fixture = Fixture::new();
    let (_daemon, docker_host) = FakeDaemon::serve().await;
    let api = fixture.serve(&docker_host, "none").await;
    let mut changes = api
        .changes()
        .follow(&Follow {
            cards: Vec::new(),
            swarm: true,
        })
        .await
        .expect("followed");
    let state = swarm_change(&mut changes).await;
    let read = api.swarm().view().await.expect("the swarm");

    assert_eq!(state.version.as_deref(), read.version(&Shown::Swarm));

    api.store().install("gamma").await.expect("installed");

    let installed = swarm_change(&mut changes).await;
    let read = api.swarm().view().await.expect("the swarm");
    let SwarmView::Manager(cluster) = &read.value else {
        panic!("a manager's view");
    };

    assert!(
        cluster
            .stacks
            .iter()
            .any(|stack| stack.name == "gamma" && stack.manageable),
        "gamma can run in the swarm"
    );
    assert_ne!(installed.version, state.version);
    assert_eq!(installed.version.as_deref(), read.version(&Shown::Swarm));
}

#[tokio::test]
async fn reads_the_swarm_of_a_worker_or_a_node_outside_one_at_its_own_version_alone() {
    for info in [
        json!({ "Swarm": { "LocalNodeState": "active", "ControlAvailable": false } }),
        json!({ "Swarm": { "LocalNodeState": "inactive" } }),
    ] {
        let fixture = Fixture::new();
        let (daemon, docker_host) = FakeDaemon::serve().await;

        daemon.on("GET /info", &info);

        let api = fixture.serve(&docker_host, "none").await;
        let read = api.swarm().view().await.expect("the swarm");

        assert!(
            !matches!(read.value, SwarmView::Manager(_)),
            "{info}: {:?}",
            read.value
        );
        assert!(read.version(&Shown::Swarm).is_some(), "{info}");
        assert_eq!(
            read.version(&Shown::Containers),
            None,
            "{info}: the swarm's version alone, which covers the apps"
        );
    }
}
