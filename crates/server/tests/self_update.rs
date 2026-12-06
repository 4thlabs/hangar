//! Hangar's update of itself, served on port 0 and called with a session by the client of the contract, on a fake
//! daemon served on port 0 too, which answers each route as the test says and records what it was sent.

#![cfg(unix)]

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{Method, StatusCode, Uri, header::CONTENT_TYPE};
use axum::response::Response;
use axum::routing::get;
use cookie::Cookie;
use hangar_api::SelfUpdate as _;
use hangar_api::{
    Api, ApiClient, ErrorCode, SelfUpdateOutcome, SelfUpdateRun, SelfUpdateUnavailable,
    SelfUpdateView,
};
use hangar_core::{Docker, PasswordHash, Runtime};
use hangar_server::{App, Settings};
use http::header::{COOKIE, ORIGIN, SET_COOKIE};
use serde_json::{Value, json};

const URL: &str = "https://hangar.example.com";

/// The hostname of Hangar's container, its short id.
const HANGAR: &str = "4f1c2a9e7b3d";

/// The relay's name.
const RELAY: &str = "hangar-self-update";

/// When compose created Hangar's container, by the daemon's clock; a time before it, and one after.
const CREATED: &str = "2026-12-02T08:00:00.5Z";
const BEFORE: &str = "2026-12-02T08:00:00.25Z";
const AFTER: &str = "2026-12-02T08:01:00Z";

/// The relay as the daemon inspects it: its status, its exit code, and when it started.
fn relay_state(status: &str, exit_code: i64, started_at: &str) -> Value {
    json!({
        "State": {
            "Running": status == "running",
            "Status": status,
            "ExitCode": exit_code,
            "StartedAt": started_at,
        },
    })
}

/// The route that creates a container.
const CREATE: &str = "POST /containers/create";

/// How long the fake daemon takes to create a container.
const CREATE_TAKES: Duration = Duration::from_millis(200);

/// A daemon that answers each `METHOD /path` as the test says, Docker's 404 of a container that does not exist
/// otherwise, records the routes it was sent, and never sends an event. Unless the test says otherwise, it creates the
/// relay as Docker does, in a moment, as one that runs from then on, and refuses a second of its name with a 409.
#[derive(Debug, Default)]
struct FakeDaemon {
    answers: Mutex<HashMap<String, (StatusCode, Value)>>,
    routes: Mutex<Vec<String>>,
}

impl FakeDaemon {
    /// Serves the daemon on port 0, Hangar's container one compose created; the URL of `DOCKER_HOST`.
    async fn serve() -> (Arc<Self>, String) {
        let daemon = Arc::new(Self::default());

        daemon
            .on(
                &format!("GET /containers/{HANGAR}/json"),
                StatusCode::OK,
                &json!({
                    "Image": "sha256:current",
                    "Created": CREATED,
                    "Config": {
                        "Image": "ghcr.io/4thlabs/hangar:latest",
                        "Labels": {
                            "com.docker.compose.project": "hangar",
                            "com.docker.compose.service": "hangar",
                            "com.docker.compose.project.working_dir": "/srv/hangar",
                            "com.docker.compose.project.config_files": "/srv/hangar/compose.yml",
                        },
                    },
                }),
            )
            .on(
                "POST /containers/relay-id/start",
                StatusCode::NO_CONTENT,
                &Value::Null,
            )
            .on("GET /containers/json", StatusCode::OK, &json!([]));

        let router = axum::Router::new()
            .route("/v1.44/events", get(futures::future::pending::<()>))
            .fallback(Self::answer)
            .with_state(Arc::clone(&daemon));
        let url = quoll::test::spawn(router).await;

        (daemon, url.replace("http://", "tcp://"))
    }

    /// Answers `route` with `status` and `body`; no body for a `null` one.
    fn on(&self, route: &str, status: StatusCode, body: &Value) -> &Self {
        self.answers
            .lock()
            .expect("no test panics with the lock")
            .insert(route.to_owned(), (status, body.clone()));
        self
    }

    /// Creates the relay, after the moment Docker takes, which leaves another start the time to look for one: then it
    /// runs, as once started, and a second of its name is refused.
    async fn create(&self) -> (StatusCode, Value) {
        tokio::time::sleep(CREATE_TAKES).await;

        let mut answers = self.answers.lock().expect("no test panics with the lock");
        let relay = format!("GET /containers/{RELAY}/json");

        if answers.contains_key(&relay) {
            let message = format!("Conflict. The container name \"/{RELAY}\" is already in use");

            return (StatusCode::CONFLICT, json!({ "message": message }));
        }

        answers.insert(relay, (StatusCode::OK, relay_state("running", 0, AFTER)));

        (StatusCode::CREATED, json!({ "Id": "relay-id" }))
    }

    /// The routes it was sent that were not reads.
    fn changes(&self) -> Vec<String> {
        self.routes
            .lock()
            .expect("no test panics with the lock")
            .iter()
            .filter(|route| !route.starts_with("GET "))
            .cloned()
            .collect()
    }

    async fn answer(
        State(daemon): State<Arc<Self>>,
        method: Method,
        uri: Uri,
        _: Bytes,
    ) -> Response {
        let path = uri
            .path()
            .strip_prefix("/v1.44")
            .expect("the API's version")
            .to_owned();
        let route = format!("{method} {path}");

        daemon
            .routes
            .lock()
            .expect("no test panics with the lock")
            .push(route.clone());

        let answer = daemon
            .answers
            .lock()
            .expect("no test panics with the lock")
            .get(&route)
            .cloned();
        let (status, body) = match answer {
            Some(answer) => answer,
            None if route == CREATE => daemon.create().await,
            None => (
                StatusCode::NOT_FOUND,
                json!({ "message": format!("No such container: {path}") }),
            ),
        };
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

/// Serves the server of a data directory under `dir` on port 0, on the daemon of `docker_host`, its hostname
/// `hostname`; and gives the client of the contract, with Ana's session.
async fn serve(dir: &Path, docker_host: &str, hostname: Option<&str>) -> ApiClient {
    let store = dir.join("app-store");
    let hash = PasswordHash::new("correct horse").expect("hashed");

    fs::create_dir_all(store.join(".git")).expect("created");
    fs::create_dir_all(store.join("config")).expect("created");
    fs::write(
        store.join("config/hangar.yml"),
        format!("users:\n  - {{ name: Ana, email: ana@example.com, passwordHash: '{hash}' }}\n"),
    )
    .expect("written");

    let data = dir.to_str().expect("UTF-8").to_owned();
    let mut settings = Settings::read(|name| match name {
        "HANGAR_DATA_DIR" => Some(data.clone()),
        "HANGAR_STORE_URL" => Some("https://example.com/store.git".to_owned()),
        "DOMAIN" => Some("example.com".to_owned()),
        "HANGAR_URL" => Some(URL.to_owned()),
        "HANGAR_SECRET" => Some("0123456789abcdef0123456789abcdef".to_owned()),
        _ => None,
    })
    .expect("the settings are valid");

    settings.hostname = hostname.map(str::to_owned);

    let docker = Docker::with_host(docker_host).expect("a client");
    let app = App::with_runtime(&settings, Runtime::new(), docker).await;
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
    let cookie = format!("{}={}", cookie.name(), cookie.value());

    quoll::client::builder()
        .with(quoll::client::on_request(move |request, _| {
            let headers = request.headers_mut();

            headers.insert(COOKIE, cookie.parse().expect("a header's value"));
            headers.insert(ORIGIN, URL.parse().expect("a header's value"));
        }))
        .build::<Api>(&url)
        .expect("a client")
}

/// The code of a problem the server answered.
fn code(error: &quoll::Error) -> ErrorCode {
    ErrorCode::read(error).unwrap_or_else(|| panic!("a problem of the server's: {error:?}"))
}

#[tokio::test]
async fn reads_the_image_then_starts_the_relay_and_tells_it_runs() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let (daemon, docker_host) = FakeDaemon::serve().await;
    let api = serve(dir.path(), &docker_host, Some(HANGAR)).await;

    assert_eq!(
        api.self_update().status().await.expect("the status"),
        SelfUpdateView::Ready {
            image: "ghcr.io/4thlabs/hangar:latest".to_owned(),
            run: None,
        }
    );

    let started = api.self_update().start().await.expect("started");

    assert_eq!(started.image, "ghcr.io/4thlabs/hangar:latest");
    assert_eq!(
        daemon.changes(),
        ["POST /containers/create", "POST /containers/relay-id/start"]
    );

    assert_eq!(
        api.self_update().status().await.expect("the status"),
        SelfUpdateView::Unavailable {
            reason: SelfUpdateUnavailable::InProgress,
            run: Some(SelfUpdateRun {
                outcome: None,
                created_this_server: false
            }),
        }
    );

    let refused = api.self_update().start().await.expect_err("in progress");

    assert_eq!(code(&refused), ErrorCode::SelfUpdateInProgress);
    assert_eq!(daemon.changes().len(), 2, "no second relay");
}

#[tokio::test]
async fn tells_the_last_update_by_its_relay_and_whether_it_created_the_server_that_answers() {
    let image = || "ghcr.io/4thlabs/hangar:latest".to_owned();
    let run = |outcome, created_this_server| {
        Some(SelfUpdateRun {
            outcome,
            created_this_server,
        })
    };
    let succeeded = Some(SelfUpdateOutcome::Succeeded);
    let failed = Some(SelfUpdateOutcome::Failed);
    let in_progress = SelfUpdateUnavailable::InProgress;
    let cases = [
        (
            relay_state("running", 0, AFTER),
            SelfUpdateView::Unavailable {
                reason: in_progress,
                run: run(None, false),
            },
        ),
        // The new server, up while compose still exits in the relay that created it.
        (
            relay_state("running", 0, BEFORE),
            SelfUpdateView::Unavailable {
                reason: in_progress,
                run: run(None, true),
            },
        ),
        (
            relay_state("exited", 0, AFTER),
            SelfUpdateView::Ready {
                image: image(),
                run: run(succeeded, false),
            },
        ),
        (
            relay_state("exited", 0, BEFORE),
            SelfUpdateView::Ready {
                image: image(),
                run: run(succeeded, true),
            },
        ),
        (
            relay_state("exited", 1, AFTER),
            SelfUpdateView::Ready {
                image: image(),
                run: run(failed, false),
            },
        ),
        (
            relay_state("dead", 0, AFTER),
            SelfUpdateView::Ready {
                image: image(),
                run: run(failed, false),
            },
        ),
    ];

    for (relay, view) in cases {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let (daemon, docker_host) = FakeDaemon::serve().await;

        daemon.on(
            &format!("GET /containers/{RELAY}/json"),
            StatusCode::OK,
            &relay,
        );

        let api = serve(dir.path(), &docker_host, Some(HANGAR)).await;

        assert_eq!(
            api.self_update().status().await.expect("the status"),
            view,
            "{relay}"
        );
    }
}

#[tokio::test]
async fn says_why_hangar_cannot_update_itself_out_of_a_container() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let (daemon, docker_host) = FakeDaemon::serve().await;
    let api = serve(dir.path(), &docker_host, Some("nas")).await;

    assert_eq!(
        api.self_update().status().await.expect("the status"),
        SelfUpdateView::Unavailable {
            reason: SelfUpdateUnavailable::NoContainer,
            run: None,
        }
    );

    let refused = api.self_update().start().await.expect_err("no container");

    assert_eq!(code(&refused), ErrorCode::SelfUpdateNoContainer);
    assert_eq!(refused.status(), Some(StatusCode::CONFLICT));
    assert!(daemon.changes().is_empty());
}

#[tokio::test]
async fn says_why_hangar_cannot_update_itself_out_of_compose() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let (daemon, docker_host) = FakeDaemon::serve().await;

    daemon
        .on(
            &format!("GET /containers/{HANGAR}/json"),
            StatusCode::OK,
            &json!({ "Image": "sha256:current", "Config": { "Image": "hangar", "Labels": null } }),
        )
        // Not read: a daemon that fails on the relay still gets the reason, not a 503.
        .on(
            &format!("GET /containers/{RELAY}/json"),
            StatusCode::INTERNAL_SERVER_ERROR,
            &json!({ "message": "boom" }),
        );

    let api = serve(dir.path(), &docker_host, Some(HANGAR)).await;

    assert_eq!(
        api.self_update().status().await.expect("the status"),
        SelfUpdateView::Unavailable {
            reason: SelfUpdateUnavailable::NoCompose,
            run: None,
        }
    );
    assert_eq!(
        code(&api.self_update().start().await.expect_err("no compose")),
        ErrorCode::SelfUpdateNoCompose
    );
}

#[tokio::test]
async fn answers_a_daemon_that_fails_with_its_codes_and_not_its_words() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let (daemon, docker_host) = FakeDaemon::serve().await;

    daemon.on(
        CREATE,
        StatusCode::INTERNAL_SERVER_ERROR,
        &json!({ "message": "mounts denied: /srv/hangar" }),
    );

    let api = serve(dir.path(), &docker_host, Some(HANGAR)).await;
    let failed = api.self_update().start().await.expect_err("failed");

    assert_eq!(code(&failed), ErrorCode::SelfUpdateStartFailed);
    assert!(
        !format!("{failed:?}").contains("mounts denied"),
        "{failed:?}"
    );

    let unreachable = serve(dir.path(), "tcp://127.0.0.1:9", Some(HANGAR)).await;

    assert_eq!(
        code(
            &unreachable
                .self_update()
                .status()
                .await
                .expect_err("no daemon")
        ),
        ErrorCode::DockerUnavailable
    );
}

#[tokio::test]
async fn starts_one_relay_for_two_starts_at_once_and_tells_the_other_one_runs() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let (daemon, docker_host) = FakeDaemon::serve().await;
    let api = serve(dir.path(), &docker_host, Some(HANGAR)).await;

    let (first, second) = (api.self_update(), api.self_update());
    let (first, second) = tokio::join!(first.start(), second.start());
    let mut outcomes = [first, second];

    outcomes.sort_by_key(Result::is_err);

    let [started, refused] = outcomes;

    assert_eq!(
        started.expect("one starts").image,
        "ghcr.io/4thlabs/hangar:latest"
    );
    assert_eq!(
        code(&refused.expect_err("the other is refused")),
        ErrorCode::SelfUpdateInProgress
    );
    assert_eq!(
        daemon.changes(),
        [CREATE, "POST /containers/relay-id/start"]
    );
}
