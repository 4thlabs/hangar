//! The Docker routes, served on port 0 and called with a session by the client of the contract and by reqwest, on a
//! fake daemon served on port 0 too, whose containers and events the test writes.

#![cfg(unix)]

use std::collections::HashMap;
use std::convert::Infallible;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use cookie::Cookie;
use futures::{Stream, StreamExt, stream};
use hangar_api::Changes as _;
use hangar_api::Docker as _;
use hangar_api::Swarm as _;
use hangar_api::{
    Api, ApiClient, Change, Config as _, ConfigSource, ContainerHealth, ErrorCode, Follow, Limit,
    LogEvent, LogRead, ProjectStatus, ProjectSummary, Session, Shown, SwarmView,
};
use hangar_core::{Docker, PasswordHash};
use hangar_server::{App, Settings};
use http::StatusCode;
use http::header::{COOKIE, ORIGIN, SET_COOKIE};
use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc};
use tokio::time::Instant;

const URL: &str = "https://hangar.example.com";

/// How long a test waits for what it checks before it fails.
const PATIENCE: Duration = Duration::from_secs(30);

/// How many lines every container's log holds: more than the 200 a log starts with.
const LOG_LINES: usize = 250;

/// The line `number` of a container's log, from 1, as a container with a TTY writes it.
fn log_line(number: usize) -> String {
    format!("2026-11-26T10:00:00.000000000Z line {number}")
}

/// The lines `numbers` of a container's log, then its end.
fn log_events(numbers: std::ops::RangeInclusive<usize>) -> Vec<LogEvent> {
    numbers
        .map(|number| LogEvent::Line {
            line: log_line(number),
        })
        .chain([LogEvent::End])
        .collect()
}

/// The full id of the container of `alpha`, which is installed.
fn alpha_id() -> String {
    "a".repeat(64)
}

/// The full id of the container of `beta`, which is not.
fn beta_id() -> String {
    "b".repeat(64)
}

/// A daemon the test writes: its containers, the events it sends on its one connection, and the calls it got.
#[derive(Default)]
struct FakeDaemon {
    containers: Mutex<Vec<Value>>,
    events: Mutex<Option<mpsc::UnboundedReceiver<Value>>>,
    /// The lists of the compose containers, which the server keeps: not the overview's, of every container.
    lists: AtomicUsize,
    /// The lists of the volumes, which only the overview reads.
    volume_lists: AtomicUsize,
    /// When each list of the compose containers was asked, answered or failed.
    asked: Mutex<Vec<Instant>>,
    /// When each list of the unused volumes was asked, one per load of the overview.
    overviews: Mutex<Vec<Instant>>,
    /// The lists of the images: one per load of the images, and one per load of the overview.
    image_lists: AtomicUsize,
    /// The reads of the info: one per load of the images, of the overview and of the swarm.
    infos: AtomicUsize,
    listed: Notify,
    /// Held by a test, the lists and the info wait until it lets go.
    gate: tokio::sync::Mutex<()>,
    /// Set, the lists and the info answer a 500, as a daemon that went down.
    is_down: AtomicBool,
    /// Set, the events answer a 403, as a socket proxy that forbids them.
    refuses_events: AtomicBool,
    /// The `tail` each read of a log asked for.
    tails: Mutex<Vec<String>>,
}

impl FakeDaemon {
    /// The list entry of a container of `project`'s service `web`, in `state`.
    fn container(id: &str, project: &str, state: &str) -> Value {
        json!({
            "Id": id,
            "Names": [format!("/{project}-web-1")],
            "Image": "nginx:alpine",
            "ImageID": "sha256:nginx",
            "State": state,
            "Status": "Up 2 minutes",
            "Labels": {
                "com.docker.compose.project": project,
                "com.docker.compose.service": "web",
                "com.docker.compose.container-number": "1",
            },
            "Ports": [{ "IP": "0.0.0.0", "PrivatePort": 80, "PublicPort": 8080, "Type": "tcp" }],
        })
    }

    /// Serves the daemon on port 0, with `alpha` and `beta` running; the URL of `DOCKER_HOST`, and the sender of its
    /// events.
    async fn serve() -> (Arc<Self>, String, mpsc::UnboundedSender<Value>) {
        let (events, receiver) = mpsc::unbounded_channel();
        let daemon = Arc::new(Self {
            containers: Mutex::new(vec![
                Self::container(&alpha_id(), "alpha", "running"),
                Self::container(&beta_id(), "beta", "running"),
            ]),
            events: Mutex::new(Some(receiver)),
            ..Self::default()
        });
        let router = axum::Router::new()
            .route("/v1.44/containers/json", get(Self::list))
            .route("/v1.44/containers/{id}/json", get(Self::inspect))
            .route("/v1.44/containers/{id}/logs", get(Self::logs))
            .route("/v1.44/containers/{id}/stats", get(Self::stats))
            .route("/v1.44/events", get(Self::events))
            .route("/v1.44/info", get(Self::info))
            .route("/v1.44/images/json", get(Self::images))
            .route("/v1.44/volumes", get(Self::volumes))
            .with_state(Arc::clone(&daemon));
        let url = quoll::test::spawn(router).await;
        let docker_host = url.replace("http://", "tcp://");

        (daemon, docker_host, events)
    }

    /// Sets the state of the container `id`.
    fn set_state(&self, id: &str, state: &str) {
        let mut containers = self
            .containers
            .lock()
            .expect("no test panics with the lock");

        for container in containers
            .iter_mut()
            .filter(|container| container["Id"] == id)
        {
            container["State"] = state.into();
        }
    }

    /// Makes the lists and the info fail, or answer again.
    fn set_down(&self, is_down: bool) {
        self.is_down.store(is_down, Ordering::SeqCst);
    }

    /// The answer of a daemon that went down.
    fn down() -> Response {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "message": "the daemon is down" })),
        )
            .into_response()
    }

    fn lists(&self) -> usize {
        self.lists.load(Ordering::SeqCst)
    }

    /// Notes the time in `times`.
    fn record(times: &Mutex<Vec<Instant>>) {
        times
            .lock()
            .expect("no test panics with the lock")
            .push(Instant::now());
    }

    /// When each list of the compose containers was asked, answered or failed.
    fn asked(&self) -> Vec<Instant> {
        self.asked
            .lock()
            .expect("no test panics with the lock")
            .clone()
    }

    /// When each load of the overview started.
    fn overviews(&self) -> Vec<Instant> {
        self.overviews
            .lock()
            .expect("no test panics with the lock")
            .clone()
    }

    /// How many times the server loaded each value it keeps, from the calls that each load makes. The calls of a load
    /// come in any order: until they have all come, a count may be short.
    fn loads(&self) -> Loads {
        let overview = self.overviews().len();
        let images = self
            .image_lists
            .load(Ordering::SeqCst)
            .saturating_sub(overview);

        Loads {
            containers: self.asked().len(),
            images,
            overview,
            swarm: self
                .infos
                .load(Ordering::SeqCst)
                .saturating_sub(images + overview),
        }
    }

    fn volume_lists(&self) -> usize {
        self.volume_lists.load(Ordering::SeqCst)
    }

    /// Once the daemon has listed the compose containers `count` times.
    async fn listed(&self, count: usize) {
        self.answered(|daemon| daemon.lists() >= count).await;
    }

    /// Once `done` holds of the daemon, as it answers a list of its containers or of its volumes.
    async fn answered(&self, done: impl Fn(&Self) -> bool) {
        within("the daemon's answers", async {
            while !done(self) {
                self.listed.notified().await;
            }
        })
        .await;
    }

    /// The containers that `filters` keep: by label, `name` or `name=value`, and the running ones unless `all`.
    async fn list(
        State(daemon): State<Arc<Self>>,
        Query(query): Query<HashMap<String, String>>,
    ) -> Response {
        drop(daemon.gate.lock().await);

        let filters: HashMap<String, Vec<String>> =
            serde_json::from_str(&query["filters"]).expect("the filters are JSON");

        if filters.contains_key("label") {
            Self::record(&daemon.asked);
        }

        if daemon.is_down.load(Ordering::SeqCst) {
            daemon.listed.notify_waiters();

            return Self::down();
        }

        let all = query["all"] == "true";
        let containers = daemon
            .containers
            .lock()
            .expect("no test panics with the lock")
            .clone();
        let kept = containers
            .into_iter()
            .filter(|container| all || container["State"] == "running")
            .filter(|container| {
                filters.get("label").into_iter().flatten().all(|label| {
                    match label.split_once('=') {
                        Some((name, value)) => container["Labels"][name] == value,
                        None => !container["Labels"][label].is_null(),
                    }
                })
            })
            .collect();

        // Counted once answered, which is what a test that awaits a list waits for.
        if filters.contains_key("label") {
            daemon.lists.fetch_add(1, Ordering::SeqCst);
        }

        daemon.listed.notify_waiters();

        Json::<Vec<Value>>(kept).into_response()
    }

    async fn inspect(Path(_): Path<String>) -> Json<Value> {
        Json(json!({ "RestartCount": 1, "State": { "Health": { "Status": "healthy" } } }))
    }

    /// The last `tail` lines of the log, as a container with a TTY writes them, then the end, as the container
    /// stopped: the whole log for a `tail` that is not a number, as the daemon reads it.
    async fn logs(
        State(daemon): State<Arc<Self>>,
        Path(_): Path<String>,
        Query(query): Query<HashMap<String, String>>,
    ) -> Response {
        let tail = query.get("tail").cloned().unwrap_or_default();
        let count = tail.parse().unwrap_or(LOG_LINES).min(LOG_LINES);
        let lines: String = (LOG_LINES - count + 1..=LOG_LINES)
            .map(|number| format!("{}\n", log_line(number)))
            .collect();

        daemon
            .tails
            .lock()
            .expect("no test panics with the lock")
            .push(tail);

        ([(CONTENT_TYPE, "application/vnd.docker.raw-stream")], lines).into_response()
    }

    /// The `tail` each read of a log asked for.
    fn tails(&self) -> Vec<String> {
        self.tails
            .lock()
            .expect("no test panics with the lock")
            .clone()
    }

    async fn stats(Path(_): Path<String>) -> Json<Value> {
        Json(json!({
            "cpu_stats": { "cpu_usage": { "total_usage": 100 }, "system_cpu_usage": 1_000, "online_cpus": 2 },
            "memory_stats": { "usage": 3_072, "limit": 4_096, "stats": { "inactive_file": 1_024 } },
        }))
    }

    /// The events the test sends, on the first connection; the others wait forever.
    async fn events(State(daemon): State<Arc<Self>>) -> Response {
        if daemon.refuses_events.load(Ordering::SeqCst) {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "message": "the events are forbidden" })),
            )
                .into_response();
        }

        let receiver = daemon
            .events
            .lock()
            .expect("no test panics with the lock")
            .take();
        let lines: std::pin::Pin<Box<dyn Stream<Item = Result<String, Infallible>> + Send>> =
            match receiver {
                Some(receiver) => Box::pin(stream::unfold(receiver, |mut receiver| async move {
                    let event = receiver.recv().await?;

                    Some((Ok(format!("{event}\n")), receiver))
                })),
                None => Box::pin(stream::pending()),
            };

        (
            [(CONTENT_TYPE, "application/json")],
            Body::from_stream(lines),
        )
            .into_response()
    }

    async fn info(State(daemon): State<Arc<Self>>) -> Response {
        drop(daemon.gate.lock().await);
        daemon.infos.fetch_add(1, Ordering::SeqCst);
        daemon.listed.notify_waiters();

        if daemon.is_down.load(Ordering::SeqCst) {
            return Self::down();
        }

        Json(json!({
            "ServerVersion": "29.0.1",
            "Containers": 3,
            "ContainersRunning": 2,
            "ContainersStopped": 1,
            "MemTotal": 16_000,
        }))
        .into_response()
    }

    /// The image the containers run, and one no container uses.
    async fn images(State(daemon): State<Arc<Self>>) -> Json<Value> {
        daemon.image_lists.fetch_add(1, Ordering::SeqCst);
        daemon.listed.notify_waiters();

        Json(json!([{ "Id": "sha256:nginx" }, { "Id": "sha256:old" }]))
    }

    /// The volumes of the local driver, the one no container mounts alone when `filters` asks the dangling ones.
    async fn volumes(
        State(daemon): State<Arc<Self>>,
        Query(query): Query<HashMap<String, String>>,
    ) -> Json<Value> {
        let filters: HashMap<String, Vec<String>> =
            serde_json::from_str(&query["filters"]).expect("the filters are JSON");

        assert_eq!(filters["driver"], ["local"], "{filters:?}");

        let volumes = match filters.get("dangling").map(Vec::as_slice) {
            Some([dangling]) if dangling == "true" => {
                Self::record(&daemon.overviews);

                json!([{ "Name": "cache" }])
            }
            None => json!([{ "Name": "data" }, { "Name": "cache" }]),
            Some(_) => panic!("an unexpected filter: {filters:?}"),
        };

        daemon.volume_lists.fetch_add(1, Ordering::SeqCst);
        daemon.listed.notify_waiters();

        Json(json!({ "Volumes": volumes, "Warnings": null }))
    }
}

/// How many times the server loaded each value it keeps of the daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Loads {
    containers: usize,
    images: usize,
    overview: usize,
    swarm: usize,
}

impl Loads {
    /// `count` loads of each value.
    fn each(count: usize) -> Self {
        Self {
            containers: count,
            images: count,
            overview: count,
            swarm: count,
        }
    }
}

/// A data directory with a store of `alpha`, installed, with its icon and its category, and `beta`, not installed.
struct Fixture {
    _dir: tempfile::TempDir,
    data: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let data = dir.path().join("data");
        let store = data.join("app-store");

        fs::create_dir_all(store.join(".git")).expect("created");
        fs::create_dir_all(store.join("config")).expect("created");

        for (app, compose) in [
            (
                "alpha",
                "x-hangar:\n  icon: alpha.svg\nservices:\n  web:\n    image: nginx:alpine\n",
            ),
            ("beta", "services:\n  web:\n    image: nginx:alpine\n"),
        ] {
            fs::create_dir_all(store.join("store").join(app)).expect("created");
            fs::write(store.join("store").join(app).join("compose.yml"), compose).expect("written");
        }

        fs::create_dir_all(data.join("app-installed")).expect("created");
        std::os::unix::fs::symlink(store.join("store/alpha"), data.join("app-installed/alpha"))
            .expect("linked");

        let hash = PasswordHash::new("correct horse").expect("hashed");

        fs::write(
            store.join("config/hangar.yml"),
            format!(
                "categories:\n  - {{ name: Media, color: blue, stacks: [alpha] }}\nusers:\n  - {{ name: Ana, email: \
                 ana@example.com, passwordHash: '{hash}' }}\n"
            ),
        )
        .expect("written");

        Self { _dir: dir, data }
    }

    /// The server on `docker`, served on port 0, and its state, to start; Ana signed in.
    async fn serve(&self, docker: Docker) -> (Server, App) {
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
        let app = App::new(&settings, docker).await;
        let router = hangar_server::server(&settings)
            .into_router(hangar_server::router(app.clone()).expect("the tools are named"));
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

        assert_eq!(cookie.name(), Session::HTTPS_COOKIE);

        let server = Server {
            url,
            cookie: format!("{}={}", cookie.name(), cookie.value()),
        };

        (server, app)
    }
}

/// The server of a test, and the session of its user.
struct Server {
    url: String,
    cookie: String,
}

impl Server {
    /// The client of the contract, with the session.
    fn api(&self) -> ApiClient {
        let cookie = self.cookie.clone();

        quoll::client::builder()
            .with(quoll::client::on_request(move |request, _| {
                request
                    .headers_mut()
                    .insert(COOKIE, cookie.parse().expect("a header's value"));
            }))
            .build::<Api>(&self.url)
            .expect("a client")
    }

    /// `GET path`'s status and JSON.
    async fn get(&self, path: &str) -> (StatusCode, Value) {
        let response = reqwest::Client::new()
            .get(format!("{}{path}", self.url))
            .header(COOKIE, &self.cookie)
            .send()
            .await
            .expect("the server answers");
        let status = response.status();

        (status, response.json().await.expect("JSON"))
    }
}

/// What `future` gives, within [`PATIENCE`].
async fn within<T>(what: &str, future: impl Future<Output = T>) -> T {
    tokio::time::timeout(PATIENCE, future)
        .await
        .unwrap_or_else(|_| panic!("{what} did not come within {PATIENCE:?}"))
}

/// Waits until `check` holds, asked every 20 ms; panics, naming `what`, past 5 s: how long a change written outside the
/// server takes to be seen, at most.
async fn seen<F, Fut>(what: &str, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    let deadline = Instant::now() + Duration::from_secs(5);

    while !check().await {
        assert!(Instant::now() < deadline, "{what} is not seen within 5 s");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The next item of `stream`, within [`PATIENCE`].
async fn next<S: Stream + Unpin>(what: &str, stream: &mut S) -> S::Item {
    within(what, stream.next())
        .await
        .unwrap_or_else(|| panic!("the stream ended before {what}"))
}

/// The apps, read again until `done` holds of them, within [`PATIENCE`].
async fn projects_until(
    api: &ApiClient,
    done: impl Fn(&[ProjectSummary]) -> bool,
) -> quoll::Result<Vec<ProjectSummary>> {
    within("the apps", async {
        loop {
            let apps = api.docker().projects().await?.value;

            if done(&apps) {
                return Ok(apps);
            }

            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
}

fn docker(docker_host: &str) -> Docker {
    Docker::with_host(docker_host).expect("a client")
}

#[tokio::test]
async fn the_docker_routes_take_a_session() {
    let fixture = Fixture::new();
    let (_, docker_host, _events) = FakeDaemon::serve().await;
    let (server, _) = fixture.serve(docker(&docker_host)).await;

    for path in [
        "/api/docker/apps",
        "/api/docker/apps/alpha",
        "/api/docker/stats",
        "/api/docker/overview",
    ] {
        let response = reqwest::get(format!("{}{path}", server.url))
            .await
            .expect("the server answers");

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
    }
}

#[tokio::test]
async fn lists_the_installed_apps_with_their_icon_and_category_and_details_one() -> quoll::Result<()>
{
    let fixture = Fixture::new();
    let (_, docker_host, _events) = FakeDaemon::serve().await;
    let (server, _) = fixture.serve(docker(&docker_host)).await;
    let api = server.api();

    let projects = api.docker().projects().await?.value;
    let detail = api.docker().project("alpha").await?.value;

    assert_eq!(projects.len(), 1, "beta is not installed: {projects:?}");
    assert_eq!(projects[0].name, "alpha");
    assert_eq!(projects[0].icon.as_deref(), Some("alpha.svg"));
    assert_eq!(
        projects[0]
            .category
            .as_ref()
            .map(|category| category.name.as_str()),
        Some("Media")
    );
    assert_eq!(projects[0].status, ProjectStatus::Running);
    assert_eq!(projects[0].container_ids, [alpha_id()]);
    assert_eq!(detail.summary, projects[0]);
    assert_eq!(detail.services.len(), 1);

    let container = &detail.services[0].containers[0];

    assert_eq!(
        (container.name.as_str(), container.restart_count),
        ("alpha-web-1", Some(1))
    );
    assert_eq!(container.health, Some(ContainerHealth::Healthy));
    assert_eq!(container.ports[0].public_port, 8080);
    Ok(())
}

#[tokio::test]
async fn files_the_apps_in_the_categories_of_hangar_yml_as_it_changes_by_hand_or_by_hangar()
-> quoll::Result<()> {
    let fixture = Fixture::new();
    let (_, docker_host, _events) = FakeDaemon::serve().await;
    let (server, _) = fixture.serve(docker(&docker_host)).await;
    let api = server.api();
    let category = async || {
        let projects = api.docker().projects().await?.value;

        Ok::<_, quoll::Error>(
            projects[0]
                .category
                .as_ref()
                .map(|category| category.name.clone()),
        )
    };

    assert_eq!(category().await?.as_deref(), Some("Media"));

    let file = fixture.data.join("app-store/config/hangar.yml");
    let source = fs::read_to_string(&file).expect("read");

    fs::write(&file, source.replace("Media", "By hand")).expect("written");

    seen("a category renamed by hand", || async {
        category().await.expect("the projects").as_deref() == Some("By hand")
    })
    .await;

    api.config()
        .save(&ConfigSource {
            source: source.replace("Media", "Films"),
        })
        .await?;

    assert_eq!(category().await?.as_deref(), Some("Films"));
    Ok(())
}

#[tokio::test]
async fn answers_404_with_its_code_for_an_app_not_installed() {
    let fixture = Fixture::new();
    let (_, docker_host, _events) = FakeDaemon::serve().await;
    let (server, _) = fixture.serve(docker(&docker_host)).await;

    let error = server
        .api()
        .docker()
        .project("beta")
        .await
        .expect_err("beta is not installed");
    let problem = error.detail().expect("a problem");

    assert_eq!(error.status(), Some(StatusCode::NOT_FOUND));
    assert_eq!(problem.kind(), "/problems/docker.unknown_project");
    assert_eq!(problem.detail(), Some("no app beta is installed"));
    assert_eq!(
        ErrorCode::read(&error),
        Some(ErrorCode::UnknownProject {
            project: "beta".to_owned()
        })
    );
}

#[tokio::test]
async fn details_an_app_installed_but_never_started_as_stopped_with_no_service() -> quoll::Result<()>
{
    let fixture = Fixture::new();
    let (daemon, docker_host, _events) = FakeDaemon::serve().await;

    daemon
        .containers
        .lock()
        .expect("no test panics with the lock")
        .retain(|container| container["Id"] != alpha_id());

    let (server, _) = fixture.serve(docker(&docker_host)).await;
    let detail = server.api().docker().project("alpha").await?.value;

    assert_eq!(detail.summary.name, "alpha");
    assert_eq!(detail.summary.status, ProjectStatus::Stopped);
    assert_eq!(
        (detail.summary.service_count, detail.summary.running_count),
        (0, 0)
    );
    assert!(detail.summary.container_ids.is_empty());
    assert!(detail.services.is_empty(), "{:?}", detail.services);
    Ok(())
}

#[tokio::test]
async fn reads_the_containers_once_then_again_when_an_event_says_they_changed() -> quoll::Result<()>
{
    let fixture = Fixture::new();
    let (daemon, docker_host, events) = FakeDaemon::serve().await;
    let (server, app) = fixture.serve(docker(&docker_host)).await;
    let api = server.api();

    api.docker().projects().await?;
    // Followed once the containers are kept: its connection reloads them, as nothing was followed before it, and so
    // may the first tick that keeps them warm. Both are over once the connection's batch of a quarter of a second has.
    app.start().await;
    daemon.listed(2).await;
    tokio::time::sleep(Duration::from_secs(1)).await;

    let settled = daemon.lists();

    daemon.set_state(&alpha_id(), "exited");

    let kept = api.docker().projects().await?.value;

    assert_eq!(
        kept[0].status,
        ProjectStatus::Running,
        "no event said the containers changed"
    );
    assert_eq!(daemon.lists(), settled, "the containers are kept");

    events
        .send(json!({
            "Type": "container",
            "Action": "die",
            "Actor": { "ID": alpha_id(), "Attributes": { "com.docker.compose.project": "alpha" } },
        }))
        .expect("the daemon follows");

    projects_until(&api, |apps| apps[0].status == ProjectStatus::Stopped).await?;
    assert_eq!(daemon.lists(), settled + 1);
    Ok(())
}

#[tokio::test]
async fn follows_a_log_of_a_container_of_the_app_to_its_end_from_its_last_200_lines()
-> quoll::Result<()> {
    let fixture = Fixture::new();
    let (daemon, docker_host, _events) = FakeDaemon::serve().await;
    let (server, _) = fixture.serve(docker(&docker_host)).await;

    let events: Vec<LogEvent> = server
        .api()
        .docker()
        .logs("alpha", &alpha_id()[..12], &LogRead::default())
        .await?
        .map(|event| event.expect("an event"))
        .collect()
        .await;

    assert_eq!(events, log_events(LOG_LINES - 199..=LOG_LINES));
    assert_eq!(daemon.tails(), ["200"]);
    Ok(())
}

#[tokio::test]
async fn follows_a_log_of_a_container_from_the_tail_asked() -> quoll::Result<()> {
    let fixture = Fixture::new();
    let (daemon, docker_host, _events) = FakeDaemon::serve().await;
    let (server, _) = fixture.serve(docker(&docker_host)).await;
    let read = LogRead {
        tail: Limit::new(3),
    };

    let events: Vec<LogEvent> = server
        .api()
        .docker()
        .logs("alpha", &alpha_id()[..12], &read)
        .await?
        .map(|event| event.expect("an event"))
        .collect()
        .await;

    assert_eq!(events, log_events(LOG_LINES - 2..=LOG_LINES));
    assert_eq!(daemon.tails(), ["3"]);
    Ok(())
}

#[tokio::test]
async fn answers_400_for_a_tail_not_from_1_to_200_and_asks_the_daemon_nothing() {
    let fixture = Fixture::new();
    let (daemon, docker_host, _events) = FakeDaemon::serve().await;
    let (server, _) = fixture.serve(docker(&docker_host)).await;

    for (tail, why) in [
        ("0", "expected a number from 1 to 200, not 0"),
        ("201", "expected a number from 1 to 200, not 201"),
        ("all", "invalid digit found in string"),
        ("-5", "invalid digit found in string"),
    ] {
        let (status, problem) = server
            .get(&format!(
                "/api/docker/apps/alpha/containers/{}/logs?tail={tail}",
                &alpha_id()[..12]
            ))
            .await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "{tail}");
        assert_eq!(
            problem,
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
async fn answers_404_for_the_log_of_a_container_of_another_app() {
    let fixture = Fixture::new();
    let (_, docker_host, _events) = FakeDaemon::serve().await;
    let (server, _) = fixture.serve(docker(&docker_host)).await;

    for container in [beta_id(), "web".to_owned()] {
        let (status, problem) = server
            .get(&format!(
                "/api/docker/apps/alpha/containers/{container}/logs"
            ))
            .await;

        assert_eq!(status, StatusCode::NOT_FOUND, "{container}");
        assert_eq!(
            problem,
            json!({
                "type": "/problems/docker.unknown_container",
                "title": "Not Found",
                "status": 404,
                "detail": format!("the app alpha has no container {container}"),
                "project": "alpha",
                "container": container,
            })
        );
    }
}

#[tokio::test]
async fn streams_the_usage_of_the_running_containers_of_the_installed_apps_alone()
-> quoll::Result<()> {
    let fixture = Fixture::new();
    let (_, docker_host, _events) = FakeDaemon::serve().await;
    let (server, _) = fixture.serve(docker(&docker_host)).await;

    let mut frames = server.api().docker().stats().await?;
    let frame = next("a frame", &mut frames).await?;
    let alpha = frame.containers[&alpha_id()];

    assert_eq!(
        frame.containers.keys().collect::<Vec<_>>(),
        [&alpha_id()],
        "beta is not installed"
    );
    assert_eq!(alpha.cpu_percent, None, "the first frame has no CPU share");
    assert_eq!(
        (alpha.memory_usage, alpha.memory_limit),
        (Some(2_048), Some(4_096))
    );
    Ok(())
}

#[tokio::test]
async fn streams_the_usage_of_an_app_installed_while_it_is_followed() -> quoll::Result<()> {
    let fixture = Fixture::new();
    let (_, docker_host, _events) = FakeDaemon::serve().await;
    let (server, _) = fixture.serve(docker(&docker_host)).await;
    let mut frames = server.api().docker().stats().await?;

    assert!(
        !next("a frame", &mut frames)
            .await?
            .containers
            .contains_key(&beta_id())
    );

    let installed = reqwest::Client::new()
        .post(format!("{}/api/store/apps/beta/install", server.url))
        .header(COOKIE, &server.cookie)
        .header(ORIGIN, URL)
        .send()
        .await
        .expect("the server answers");

    assert_eq!(installed.status(), StatusCode::OK);

    // A frame a second: the one after the install has beta.
    within("beta's usage", async {
        while !next("a frame", &mut frames)
            .await
            .expect("a frame")
            .containers
            .contains_key(&beta_id())
        {}
    })
    .await;
    Ok(())
}

#[tokio::test]
async fn streams_the_usage_of_an_app_linked_by_hand_while_it_is_followed() -> quoll::Result<()> {
    let fixture = Fixture::new();
    let (_, docker_host, _events) = FakeDaemon::serve().await;
    let (server, _) = fixture.serve(docker(&docker_host)).await;
    let mut frames = server.api().docker().stats().await?;

    assert!(
        !next("a frame", &mut frames)
            .await?
            .containers
            .contains_key(&beta_id())
    );

    // As the CLI or an operator over SSH links it: the watcher sees it, and no route of the server tells.
    std::os::unix::fs::symlink(
        fixture.data.join("app-store/store/beta"),
        fixture.data.join("app-installed/beta"),
    )
    .expect("linked");

    within("beta's usage", async {
        while !next("a frame", &mut frames)
            .await
            .expect("a frame")
            .containers
            .contains_key(&beta_id())
        {}
    })
    .await;
    Ok(())
}

#[tokio::test]
async fn streams_the_usage_of_an_app_linked_by_hand_while_hangar_yml_is_not_there()
-> quoll::Result<()> {
    let fixture = Fixture::new();
    let (_, docker_host, _events) = FakeDaemon::serve().await;
    let (server, _) = fixture.serve(docker(&docker_host)).await;

    // Taken away once Ana is signed in, as while git or an editor writes it: the apps are listed with the defaults.
    fs::remove_file(fixture.data.join("app-store/config/hangar.yml")).expect("removed");

    let mut frames = server.api().docker().stats().await?;

    assert!(
        !next("a frame", &mut frames)
            .await?
            .containers
            .contains_key(&beta_id())
    );

    std::os::unix::fs::symlink(
        fixture.data.join("app-store/store/beta"),
        fixture.data.join("app-installed/beta"),
    )
    .expect("linked");

    within("beta's usage", async {
        while !next("a frame", &mut frames)
            .await
            .expect("a frame")
            .containers
            .contains_key(&beta_id())
        {}
    })
    .await;
    Ok(())
}

#[tokio::test]
async fn gives_the_usage_of_the_whole_host() -> quoll::Result<()> {
    let fixture = Fixture::new();
    let (_, docker_host, _events) = FakeDaemon::serve().await;
    let (server, _) = fixture.serve(docker(&docker_host)).await;

    let overview = server.api().docker().overview().await?.value;

    assert_eq!(
        (overview.version.as_str(), overview.memory),
        ("29.0.1", 16_000)
    );
    assert_eq!(
        (overview.containers.total, overview.containers.running),
        (3, 2)
    );
    assert_eq!((overview.images.total, overview.images.unused), (2, 1));
    assert_eq!(
        (
            overview.volumes.total,
            overview.volumes.in_use,
            overview.volumes.unused
        ),
        (2, 1, 1)
    );
    Ok(())
}

#[tokio::test]
async fn answers_503_with_its_code_when_the_daemon_does_not_answer() {
    let fixture = Fixture::new();
    let (server, _) = fixture.serve(docker("tcp://127.0.0.1:9")).await;

    for path in [
        "/api/docker/apps",
        "/api/docker/apps/alpha",
        "/api/docker/stats",
        "/api/docker/overview",
    ] {
        let (status, problem) = server.get(path).await;

        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{path}");
        assert_eq!(
            problem["detail"], "the Docker daemon could not be read. See the server's log.",
            "{path}"
        );
    }
}

#[tokio::test]
async fn answers_404_for_the_log_of_a_container_of_an_app_not_installed() {
    let fixture = Fixture::new();
    let (_, docker_host, _events) = FakeDaemon::serve().await;
    let (server, _) = fixture.serve(docker(&docker_host)).await;

    let (status, problem) = server
        .get(&format!(
            "/api/docker/apps/beta/containers/{}/logs",
            beta_id()
        ))
        .await;

    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(problem["detail"], "no app beta is installed");
}

#[tokio::test]
async fn lists_an_app_installed_at_once() -> quoll::Result<()> {
    let fixture = Fixture::new();
    let (_, docker_host, _events) = FakeDaemon::serve().await;
    let (server, _) = fixture.serve(docker(&docker_host)).await;
    let api = server.api();

    assert_eq!(api.docker().projects().await?.value.len(), 1);

    let installed = reqwest::Client::new()
        .post(format!("{}/api/store/apps/beta/install", server.url))
        .header(COOKIE, &server.cookie)
        .header(ORIGIN, URL)
        .send()
        .await
        .expect("the server answers");

    assert_eq!(installed.status(), StatusCode::OK);
    assert_eq!(api.docker().projects().await?.value.len(), 2);
    Ok(())
}

/// A timer every `step`, until aborted: a paused clock moves on as the runtime idles, to its nearest timer, so a `step`
/// at most while a test waits on the network, rather than to its timeout at once.
fn advancing_clock(step: Duration) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval(step);

        loop {
            ticks.tick().await;
        }
    })
}

#[tokio::test(start_paused = true)]
async fn loads_the_docker_values_at_the_start_with_no_reader() {
    let fixture = Fixture::new();
    let (daemon, docker_host, _events) = FakeDaemon::serve().await;
    let (_server, app) = fixture.serve(docker(&docker_host)).await;
    let clock = advancing_clock(Duration::from_secs(1));

    assert_eq!((daemon.lists(), daemon.volume_lists()), (0, 0));

    app.start().await;
    // The containers, and the overview, which alone lists the volumes.
    daemon
        .answered(|daemon| daemon.lists() >= 1 && daemon.volume_lists() >= 1)
        .await;
    clock.abort();
}

#[tokio::test(start_paused = true)]
async fn serves_the_apps_at_once_after_two_hours_with_no_event_nor_read() -> quoll::Result<()> {
    let fixture = Fixture::new();
    let (daemon, docker_host, _events) = FakeDaemon::serve().await;
    let (server, app) = fixture.serve(docker(&docker_host)).await;
    let api = server.api();
    let clock = advancing_clock(Duration::from_secs(1));

    app.start().await;
    daemon.listed(1).await;
    tokio::time::sleep(Duration::from_secs(2 * 3600)).await;

    // The daemon now holds every list: a read that waited on it would wait for good.
    let gate = daemon.gate.lock().await;
    let apps = tokio::time::timeout(Duration::from_secs(30), api.docker().projects())
        .await
        .expect("served at once")?;

    assert_eq!(apps.value[0].name, "alpha");
    drop(gate);
    clock.abort();
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn serves_the_swarm_at_once_after_two_hours_with_no_read_and_reads_it_again_behind()
-> quoll::Result<()> {
    let fixture = Fixture::new();
    let (daemon, docker_host, _events) = FakeDaemon::serve().await;
    let (server, app) = fixture.serve(docker(&docker_host)).await;
    let api = server.api();
    let clock = advancing_clock(Duration::from_secs(1));

    app.start().await;
    daemon.answered(|daemon| daemon.loads().swarm >= 2).await;
    tokio::time::sleep(Duration::from_secs(2 * 3600)).await;

    let loaded = daemon.loads().swarm;
    // The daemon now holds every read of its info, which a load of the swarm makes: a read that waited on it would
    // wait for good.
    let gate = daemon.gate.lock().await;
    let view = tokio::time::timeout(Duration::from_secs(30), api.swarm().view())
        .await
        .expect("served at once")?;

    assert_eq!(view.value, SwarmView::Inactive);
    drop(gate);
    daemon
        .answered(|daemon| daemon.loads().swarm > loaded)
        .await;
    clock.abort();
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn serves_the_last_apps_of_a_daemon_down_until_fresh_and_stale_then_says_it_is_unavailable() {
    let fixture = Fixture::new();
    let (daemon, docker_host, _events) = FakeDaemon::serve().await;
    let (server, app) = fixture.serve(docker(&docker_host)).await;
    let api = server.api();
    let clock = advancing_clock(Duration::from_secs(1));

    app.start().await;
    daemon.listed(1).await;
    daemon.set_down(true);

    let down = Instant::now();

    // Read again by the server as it goes stale, and failing: the last value is served.
    tokio::time::sleep(Duration::from_secs(60)).await;

    assert!(api.docker().projects().await.is_ok(), "still served");

    // Past the containers' fresh and stale, 3 minutes, and a retry.
    tokio::time::sleep_until(down + Duration::from_secs(240)).await;

    let refused = tokio::time::timeout(Duration::from_secs(30), api.docker().projects())
        .await
        .expect("answered at once")
        .expect_err("unavailable");

    assert_eq!(
        ErrorCode::read(&refused),
        Some(ErrorCode::DockerUnavailable)
    );
    clock.abort();
}

/// The step of [`advancing_clock`] for a test that times the loads: each wait on the network moves the clock a
/// hundredth of a second at most.
const FINE: Duration = Duration::from_millis(10);

/// How far a load may start from its due time in a test on [`FINE`] steps: its own calls and the ones before it.
const SLACK: Duration = Duration::from_millis(500);

/// The time between each instant of `times` and the next.
fn gaps(times: &[Instant]) -> Vec<Duration> {
    times
        .windows(2)
        .map(|pair| pair[1].duration_since(pair[0]))
        .collect()
}

/// Whether `gap` is `due`, or late by [`SLACK`] at most.
fn is_about(gap: Duration, due: Duration) -> bool {
    gap >= due && gap < due + SLACK
}

#[tokio::test(start_paused = true)]
async fn follow_loads_each_value_once_then_once_more_as_the_events_connect() {
    let fixture = Fixture::new();
    let (daemon, docker_host, _events) = FakeDaemon::serve().await;
    let (_server, app) = fixture.serve(docker(&docker_host)).await;
    let clock = advancing_clock(FINE);
    let started = Instant::now();

    app.start().await;
    daemon
        .answered(|daemon| daemon.loads() == Loads::each(1))
        .await;

    assert!(
        started.elapsed() < Duration::from_millis(250),
        "loaded at once, before the events' window ends"
    );

    // The events' first connection says everything changed: the window of a quarter of a second, two for the overview.
    tokio::time::sleep_until(started + Duration::from_secs(3)).await;

    assert_eq!(daemon.loads(), Loads::each(2));

    // The containers and the images reload 54 s after their load, the overview 270 s: none before.
    tokio::time::sleep_until(started + Duration::from_secs(50)).await;

    assert_eq!(daemon.loads(), Loads::each(2));
    clock.abort();
}

#[tokio::test(start_paused = true)]
async fn reloads_the_containers_54_s_after_each_load_and_the_overview_270_s_with_no_reader_and_not_the_swarm()
 {
    let fixture = Fixture::new();
    let (daemon, docker_host, _events) = FakeDaemon::serve().await;
    let (_server, app) = fixture.serve(docker(&docker_host)).await;
    let clock = advancing_clock(FINE);
    let started = Instant::now();

    app.start().await;
    tokio::time::sleep_until(started + Duration::from_secs(600)).await;

    let asked = daemon.asked();
    let overviews = daemon.overviews();

    // The start's load, then the events' connection's, then a warm reload every 54 s.
    assert!(asked.len() >= 12, "{:?}", gaps(&asked));
    assert!(
        gaps(&asked[1..])
            .into_iter()
            .all(|gap| is_about(gap, Duration::from_secs(54))),
        "{:?}",
        gaps(&asked)
    );
    assert!(overviews.len() >= 4, "{:?}", gaps(&overviews));
    assert!(
        gaps(&overviews[1..])
            .into_iter()
            .all(|gap| is_about(gap, Duration::from_secs(270))),
        "{:?}",
        gaps(&overviews)
    );
    // Warm by their policy: nothing follows them, as the containers are followed.
    assert!(daemon.loads().images >= 12, "{:?}", daemon.loads());
    assert_eq!(
        daemon.loads().swarm,
        2,
        "the swarm is read by its readers alone"
    );
    clock.abort();
}

#[tokio::test(start_paused = true)]
async fn asks_a_failing_daemon_again_after_2_s_doubled_up_to_60_s() {
    let fixture = Fixture::new();
    let (daemon, docker_host, _events) = FakeDaemon::serve().await;
    let (_server, app) = fixture.serve(docker(&docker_host)).await;
    let clock = advancing_clock(FINE);
    let started = Instant::now();

    app.start().await;
    tokio::time::sleep_until(started + Duration::from_secs(3)).await;
    daemon.set_down(true);

    let kept = daemon.asked().len();

    tokio::time::sleep_until(started + Duration::from_secs(330)).await;

    let asked = daemon.asked();
    // The warm reload of 54 s that failed first, then a wait from each failure.
    let waits = gaps(&asked[kept..]);
    let due = [2, 4, 8, 16, 32, 60, 60].map(Duration::from_secs);

    assert!(waits.len() >= due.len(), "{waits:?}");
    assert!(
        waits
            .iter()
            .zip(due)
            .all(|(&wait, due)| is_about(wait, due)),
        "{waits:?}"
    );
    clock.abort();
}

#[tokio::test(start_paused = true)]
async fn loads_at_once_for_a_read_with_no_value_whatever_the_wait_after_a_failure() {
    let fixture = Fixture::new();
    let (daemon, docker_host, _events) = FakeDaemon::serve().await;
    let (server, app) = fixture.serve(docker(&docker_host)).await;
    let api = server.api();
    let clock = advancing_clock(FINE);

    daemon.set_down(true);
    app.start().await;
    // The start's load and the events' connection's, both failed: the start's is tried again 2 s after its failure,
    // and nothing else loads before.
    daemon.answered(|daemon| daemon.asked().len() >= 2).await;

    let read = Instant::now();
    let refused = api.docker().projects().await.expect_err("unavailable");
    let asked = daemon.asked();

    assert_eq!(
        ErrorCode::read(&refused),
        Some(ErrorCode::DockerUnavailable)
    );
    assert_eq!(asked.len(), 3, "the read loads");
    assert!(asked[2] - read < SLACK, "at once: {:?}", asked[2] - read);
    clock.abort();
}

#[tokio::test(start_paused = true)]
async fn reloads_the_containers_once_for_a_burst_of_events_a_quarter_of_a_second_after_the_first() {
    let fixture = Fixture::new();
    let (daemon, docker_host, events) = FakeDaemon::serve().await;
    let (_server, app) = fixture.serve(docker(&docker_host)).await;
    let clock = advancing_clock(FINE);
    let started = Instant::now();

    app.start().await;
    tokio::time::sleep_until(started + Duration::from_secs(3)).await;

    let kept = daemon.asked().len();
    let first = Instant::now();

    for _ in 0..5 {
        events
            .send(json!({
                "Type": "container",
                "Action": "die",
                "Actor": { "ID": alpha_id(), "Attributes": { "com.docker.compose.project": "alpha" } },
            }))
            .expect("the daemon follows");
        // The events of the burst, spread over its window.
        tokio::time::sleep(Duration::from_millis(40)).await;
    }

    tokio::time::sleep_until(first + Duration::from_secs(2)).await;

    let asked = daemon.asked();

    assert_eq!(asked.len(), kept + 1, "one reload for the burst");
    assert!(
        is_about(asked[kept] - first, Duration::from_millis(250)),
        "{:?}",
        asked[kept] - first
    );
    clock.abort();
}

#[tokio::test]
async fn streams_the_usage_of_a_container_that_starts_while_it_is_followed() -> quoll::Result<()> {
    let fixture = Fixture::new();
    let (daemon, docker_host, events) = FakeDaemon::serve().await;
    let (server, app) = fixture.serve(docker(&docker_host)).await;
    let started = "c".repeat(64);

    app.start().await;

    let mut frames = server.api().docker().stats().await?;

    assert!(
        !next("a frame", &mut frames)
            .await?
            .containers
            .contains_key(&started)
    );

    daemon
        .containers
        .lock()
        .expect("no test panics with the lock")
        .push(FakeDaemon::container(&started, "alpha", "running"));
    events
        .send(json!({
            "Type": "container",
            "Action": "start",
            "Actor": { "ID": started, "Attributes": { "com.docker.compose.project": "alpha" } },
        }))
        .expect("the daemon follows");

    // A frame a second: the one after the containers' reload has it.
    within("the usage of the container started", async {
        while !next("a frame", &mut frames)
            .await
            .expect("a frame")
            .containers
            .contains_key(&started)
        {}
    })
    .await;
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn loads_each_value_at_the_start_until_the_daemon_answers_with_its_events_refused() {
    let fixture = Fixture::new();
    let (daemon, docker_host, _events) = FakeDaemon::serve().await;
    let (_server, app) = fixture.serve(docker(&docker_host)).await;
    let clock = advancing_clock(FINE);

    daemon.refuses_events.store(true, Ordering::SeqCst);
    daemon.set_down(true);

    let started = Instant::now();

    app.start().await;
    // Failed at 0, then 2 s, 4 s and 8 s after each failure: the next is due at 30 s.
    tokio::time::sleep_until(started + Duration::from_secs(20)).await;

    let asked = daemon.asked();
    let due = [2, 4, 8].map(Duration::from_secs);

    assert_eq!(asked.len(), 4, "{:?}", gaps(&asked));
    assert!(
        gaps(&asked)
            .into_iter()
            .zip(due)
            .all(|(gap, due)| is_about(gap, due)),
        "{:?}",
        gaps(&asked)
    );

    daemon.set_down(false);
    daemon.listed(1).await;

    assert!(
        is_about(started.elapsed(), Duration::from_secs(30)),
        "{:?}",
        started.elapsed()
    );

    // Loaded: kept warm from then on, its next load 54 s after this one.
    tokio::time::sleep_until(started + Duration::from_secs(80)).await;

    assert_eq!(daemon.asked().len(), 5, "{:?}", gaps(&daemon.asked()));
    assert_eq!(
        daemon.loads().swarm,
        1,
        "the swarm is loaded once at the start"
    );

    // The images and the overview, which list the containers too, failed with them, and were tried again by their own
    // waits, with no event to reload them: the images at 0, 2, 6, 14 and 30 s, then every 54 s, at 84 s to 354 s; the
    // overview at the same five times, then 270 s after its load at 30 s.
    tokio::time::sleep_until(started + Duration::from_secs(400)).await;

    let loads = daemon.loads();

    assert_eq!(
        (loads.images, loads.overview),
        (11, 6),
        "the images and the overview tried again until they are loaded, then kept warm"
    );
    clock.abort();
}

#[tokio::test(start_paused = true)]
async fn tries_a_first_load_no_more_once_a_reader_has_loaded_the_value() -> quoll::Result<()> {
    let fixture = Fixture::new();
    let (daemon, docker_host, _events) = FakeDaemon::serve().await;
    let (server, app) = fixture.serve(docker(&docker_host)).await;
    let api = server.api();
    let clock = advancing_clock(FINE);

    daemon.refuses_events.store(true, Ordering::SeqCst);
    daemon.set_down(true);

    let started = Instant::now();

    app.start().await;
    daemon.answered(|daemon| !daemon.asked().is_empty()).await;
    daemon.set_down(false);
    // Read before the first load is tried again, 2 s after it failed: the read loads them.
    api.docker().projects().await?;
    tokio::time::sleep_until(started + Duration::from_secs(50)).await;

    // The failed load at the start, the read's: the warm reload comes 54 s after the read's.
    assert_eq!(daemon.asked().len(), 2, "{:?}", gaps(&daemon.asked()));
    clock.abort();
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn follows_the_daemon_once_however_many_times_the_server_starts() {
    let fixture = Fixture::new();
    let (daemon, docker_host, _events) = FakeDaemon::serve().await;
    let (_server, app) = fixture.serve(docker(&docker_host)).await;
    let clock = advancing_clock(FINE);
    let started = Instant::now();

    app.start().await;
    app.start().await;
    tokio::time::sleep_until(started + Duration::from_secs(3)).await;

    // Once at the start, once as the events connect: a second start would load each once more.
    assert_eq!(daemon.loads(), Loads::each(2));
    clock.abort();
}

/// A follow stream of a page that shows no card, and the swarm when `swarm` says.
async fn follow(api: &ApiClient, swarm: bool) -> quoll::Events<Change> {
    api.changes()
        .follow(&Follow {
            cards: Vec::new(),
            swarm,
        })
        .await
        .expect("followed")
}

/// What `changes` tells within `wait`.
async fn told(changes: &mut quoll::Events<Change>, wait: Duration) -> Vec<Change> {
    let mut told = Vec::new();
    let _ = tokio::time::timeout(wait, async {
        while let Some(change) = changes.next().await {
            told.push(change.expect("a change"));
        }
    })
    .await;

    told
}

/// A change of `shown`, `failing` or not, its version left out: the tests of the versions check them.
fn change(shown: Shown, failing: bool) -> Change {
    Change {
        shown,
        failing,
        version: None,
    }
}

/// `told`, its version left out.
fn unversioned(told: Change) -> Change {
    change(told.shown, told.failing)
}

/// The changes of `shown` among `told`, their versions left out.
fn of(told: &[Change], shown: &Shown) -> Vec<Change> {
    told.iter()
        .filter(|change| change.shown == *shown)
        .cloned()
        .map(unversioned)
        .collect()
}

/// The event of a container of `alpha` that died.
fn alpha_died() -> Value {
    json!({
        "Type": "container",
        "Action": "die",
        "Actor": { "ID": alpha_id(), "Attributes": { "com.docker.compose.project": "alpha" } },
    })
}

#[tokio::test(start_paused = true)]
async fn tells_a_stream_the_state_of_each_value_at_its_open_and_the_swarm_only_when_asked() {
    let fixture = Fixture::new();
    let (_daemon, docker_host, _events) = FakeDaemon::serve().await;
    let (server, app) = fixture.serve(docker(&docker_host)).await;
    let api = server.api();
    let clock = advancing_clock(FINE);

    app.start().await;
    // The start's loads, and the events' connection's.
    tokio::time::sleep(Duration::from_secs(3)).await;

    let mut page = follow(&api, false).await;
    let told_page = told(&mut page, Duration::from_secs(1)).await;
    let mut cluster = follow(&api, true).await;
    let told_cluster = told(&mut cluster, Duration::from_secs(1)).await;
    let key = |change: &Change| format!("{:?}", change.shown);
    let mut told_page: Vec<Change> = told_page.into_iter().map(unversioned).collect();
    let mut told_cluster: Vec<Change> = told_cluster.into_iter().map(unversioned).collect();

    told_page.sort_by_key(key);
    told_cluster.sort_by_key(key);

    let mut values = vec![
        change(Shown::Batches, false),
        change(Shown::Containers, false),
        change(Shown::Images, false),
        change(Shown::Overview, false),
    ];

    assert_eq!(told_page, values, "each once, and no swarm");

    values.push(change(Shown::Swarm, false));
    assert_eq!(told_cluster, values, "with the swarm asked");
    clock.abort();
}

#[tokio::test(start_paused = true)]
async fn tells_the_containers_once_per_burst_of_events_and_nothing_for_a_reload_that_keeps_them() {
    let fixture = Fixture::new();
    let (daemon, docker_host, events) = FakeDaemon::serve().await;
    let (server, app) = fixture.serve(docker(&docker_host)).await;
    let api = server.api();
    let clock = advancing_clock(FINE);

    app.start().await;
    tokio::time::sleep(Duration::from_secs(3)).await;

    let mut changes = follow(&api, false).await;
    let _state = told(&mut changes, Duration::from_secs(1)).await;
    let containers = Shown::Containers;

    daemon.set_state(&alpha_id(), "exited");

    for _ in 0..5 {
        events.send(alpha_died()).expect("the daemon follows");
        tokio::time::sleep(Duration::from_millis(40)).await;
    }

    let burst = told(&mut changes, Duration::from_secs(2)).await;

    assert_eq!(
        of(&burst, &containers),
        [change(Shown::Containers, false)],
        "once for the burst, the stats feed's own notice not told again"
    );

    for _ in 0..5 {
        events.send(alpha_died()).expect("the daemon follows");
        tokio::time::sleep(Duration::from_millis(40)).await;
    }

    let kept = told(&mut changes, Duration::from_secs(2)).await;

    assert!(
        of(&kept, &containers).is_empty(),
        "the same containers: {kept:?}"
    );
    clock.abort();
}

#[tokio::test(start_paused = true)]
async fn reloads_a_followed_swarm_every_9_s_and_no_more_once_its_stream_ends() {
    let fixture = Fixture::new();
    let (daemon, docker_host, _events) = FakeDaemon::serve().await;
    let (server, app) = fixture.serve(docker(&docker_host)).await;
    let api = server.api();
    let clock = advancing_clock(FINE);

    app.start().await;
    tokio::time::sleep(Duration::from_secs(3)).await;

    let before = daemon.loads().swarm;

    tokio::time::sleep(Duration::from_secs(30)).await;
    assert_eq!(daemon.loads().swarm, before, "not followed, not reloaded");

    let changes = follow(&api, true).await;

    // Its last load is past 9 s: reloaded at once, then 9 s after each load ends.
    tokio::time::sleep(Duration::from_millis(9500 * 3)).await;

    let followed = daemon.loads().swarm;

    assert!(
        (before + 3..=before + 4).contains(&followed),
        "{before} then {followed}"
    );

    drop(changes);
    tokio::time::sleep(Duration::from_secs(1)).await;

    let ended = daemon.loads().swarm;

    tokio::time::sleep(Duration::from_secs(60)).await;
    assert_eq!(daemon.loads().swarm, ended, "no longer followed");
    clock.abort();
}

#[tokio::test(start_paused = true)]
async fn tells_a_failing_daemon_once_its_containers_kept_expire_then_once_as_it_answers_again() {
    let fixture = Fixture::new();
    let (daemon, docker_host, _events) = FakeDaemon::serve().await;
    let (server, app) = fixture.serve(docker(&docker_host)).await;
    let api = server.api();
    let clock = advancing_clock(FINE);

    app.start().await;
    tokio::time::sleep(Duration::from_secs(3)).await;

    let mut changes = follow(&api, false).await;
    let _state = told(&mut changes, Duration::from_secs(1)).await;
    let failed = daemon.asked().len();

    daemon.set_down(true);

    // The containers' reload 54 s after their load, then a wait of 2 s doubled up to 60 s: several failures, while
    // the reads are served the containers kept, fresh for 60 s then stale for 120 s.
    let served = told(&mut changes, Duration::from_secs(150)).await;

    assert!(daemon.asked().len() >= failed + 4, "{:?}", daemon.asked());
    assert!(of(&served, &Shown::Containers).is_empty(), "{served:?}");
    assert!(api.docker().projects().await.is_ok(), "served");

    let down = told(&mut changes, Duration::from_secs(90)).await;

    assert_eq!(
        of(&down, &Shown::Containers),
        [change(Shown::Containers, true)],
        "once the containers kept expire, as the reads fail"
    );
    assert!(api.docker().projects().await.is_err(), "the read fails");

    // An app installed while the daemon fails: the reads still fail, which is no change.
    let installed = reqwest::Client::new()
        .post(format!("{}/api/store/apps/beta/install", server.url))
        .header(COOKIE, &server.cookie)
        .header(ORIGIN, URL)
        .send()
        .await
        .expect("the server answers");

    assert_eq!(installed.status(), StatusCode::OK);
    assert!(
        of(
            &told(&mut changes, Duration::from_secs(1)).await,
            &Shown::Containers
        )
        .is_empty()
    );

    daemon.set_down(false);

    let back = told(&mut changes, Duration::from_secs(90)).await;

    assert_eq!(
        of(&back, &Shown::Containers),
        [change(Shown::Containers, false)],
        "the same containers, told as they load again"
    );
    clock.abort();
}

#[tokio::test]
async fn tells_the_containers_as_an_app_is_installed_or_hangar_yml_changes_by_hand()
-> quoll::Result<()> {
    let fixture = Fixture::new();
    let (_daemon, docker_host, _events) = FakeDaemon::serve().await;
    let (server, _) = fixture.serve(docker(&docker_host)).await;
    let api = server.api();

    api.docker().projects().await?;

    let mut changes = follow(&api, false).await;

    assert_eq!(
        of(
            &told(&mut changes, Duration::from_millis(500)).await,
            &Shown::Containers
        ),
        [change(Shown::Containers, false)],
        "the state, once"
    );

    let file = fixture.data.join("app-store/config/hangar.yml");
    let source = fs::read_to_string(&file).expect("read");

    fs::write(&file, source.replace("Media", "By hand")).expect("written");

    let edited = within("a change of hangar.yml", async {
        loop {
            let change = changes.next().await.expect("the stream goes on")?;

            if change.shown == Shown::Containers {
                return Ok::<_, quoll::Error>(change);
            }
        }
    })
    .await?;

    assert_eq!(unversioned(edited), change(Shown::Containers, false));

    let installed = reqwest::Client::new()
        .post(format!("{}/api/store/apps/beta/install", server.url))
        .header(COOKIE, &server.cookie)
        .header(ORIGIN, URL)
        .send()
        .await
        .expect("the server answers");

    assert_eq!(installed.status(), StatusCode::OK);
    assert_eq!(
        of(
            &told(&mut changes, Duration::from_millis(500)).await,
            &Shown::Containers
        ),
        [change(Shown::Containers, false)],
        "told once installed"
    );
    Ok(())
}

#[tokio::test]
async fn tells_the_containers_as_the_apps_read_whole_after_a_stream_opened_on_apps_never_read_whole()
-> quoll::Result<()> {
    let fixture = Fixture::new();
    let installed = fixture.data.join("app-installed");

    // A link to itself where the folder goes, which cannot be listed: the apps cannot be read from the start, and were
    // never read whole.
    fs::remove_dir_all(&installed).expect("removed");
    std::os::unix::fs::symlink(&installed, &installed).expect("linked");

    let (_daemon, docker_host, _events) = FakeDaemon::serve().await;
    let (server, _) = fixture.serve(docker(&docker_host)).await;
    let api = server.api();
    let mut changes = follow(&api, false).await;

    assert_eq!(
        of(
            &told(&mut changes, Duration::from_millis(500)).await,
            &Shown::Containers
        ),
        [change(Shown::Containers, true)],
        "the apps served nothing: the reads fail"
    );
    assert!(api.docker().projects().await.is_err(), "the read fails");

    fs::remove_file(&installed).expect("removed");
    fs::create_dir(&installed).expect("created");
    std::os::unix::fs::symlink(
        fixture.data.join("app-store/store/alpha"),
        installed.join("alpha"),
    )
    .expect("linked");

    assert_eq!(
        of(
            &told(&mut changes, Duration::from_secs(5)).await,
            &Shown::Containers
        ),
        [change(Shown::Containers, false)],
        "told as the apps read whole"
    );
    Ok(())
}

/// What `changes` tells until it has told each of `kinds` once: their first state.
async fn told_each(changes: &mut quoll::Events<Change>, kinds: &[Shown]) -> Vec<Change> {
    within("the first state of each kind", async {
        let mut told: Vec<Change> = Vec::new();

        while !kinds
            .iter()
            .all(|kind| told.iter().any(|change| change.shown == *kind))
        {
            let change = changes.next().await.expect("the stream goes on");

            told.push(change.expect("a change"));
        }

        told
    })
    .await
}

/// The next change of `shown` that `changes` tells, the others skipped.
async fn next_of(changes: &mut quoll::Events<Change>, shown: &Shown) -> Change {
    within("the next change", async {
        loop {
            let change = changes
                .next()
                .await
                .expect("the stream goes on")
                .expect("a change");

            if change.shown == *shown {
                return change;
            }
        }
    })
    .await
}

/// The version `told` gives of `shown`, the last told of it.
fn told_version(told: &[Change], shown: &Shown) -> Option<String> {
    told.iter()
        .rev()
        .find(|change| change.shown == *shown)
        .and_then(|change| change.version.clone())
}

#[tokio::test(start_paused = true)]
async fn tells_each_value_at_the_version_its_next_read_gives_the_same_through_an_equal_reload()
-> quoll::Result<()> {
    let fixture = Fixture::new();
    let (daemon, docker_host, events) = FakeDaemon::serve().await;
    let (server, app) = fixture.serve(docker(&docker_host)).await;
    let api = server.api();
    let clock = advancing_clock(FINE);

    app.start().await;

    let mut changes = follow(&api, true).await;
    let state = told_each(
        &mut changes,
        &[
            Shown::Containers,
            Shown::Images,
            Shown::Overview,
            Shown::Swarm,
        ],
    )
    .await;
    let projects = api.docker().projects().await?;
    let project = api.docker().project("alpha").await?;
    let overview = api.docker().overview().await?;
    let swarm = api.swarm().view().await?;
    let containers = told_version(&state, &Shown::Containers);

    assert!(containers.is_some(), "{state:?}");
    assert_eq!(containers.as_deref(), projects.version(&Shown::Containers));
    assert_eq!(containers.as_deref(), project.version(&Shown::Containers));
    assert_eq!(
        swarm.version(&Shown::Containers),
        None,
        "the swarm lists its own version alone, which covers the installed apps"
    );
    assert_eq!(
        told_version(&state, &Shown::Images).as_deref(),
        projects.version(&Shown::Images)
    );
    assert_eq!(
        told_version(&state, &Shown::Overview).as_deref(),
        overview.version(&Shown::Overview)
    );
    assert_eq!(
        told_version(&state, &Shown::Swarm).as_deref(),
        swarm.version(&Shown::Swarm)
    );

    // Reloaded, the same containers: the same version read, and nothing told, as the next change of the containers is
    // the one below.
    let lists = daemon.lists();

    events.send(alpha_died()).expect("the daemon follows");
    daemon.listed(lists + 1).await;
    assert_eq!(
        api.docker().projects().await?.version(&Shown::Containers),
        containers.as_deref(),
        "an equal reload keeps the version"
    );

    // Changed: another version, told, which the read that shows the change gives.
    daemon.set_state(&alpha_id(), "exited");
    events.send(alpha_died()).expect("the daemon follows");

    let changed = [next_of(&mut changes, &Shown::Containers).await];
    let read = api.docker().projects().await?;
    let alpha = read
        .value
        .iter()
        .find(|project| project.name == "alpha")
        .expect("alpha is listed");

    assert_eq!(alpha.running_count, 0, "the read shows the change");
    assert_ne!(told_version(&changed, &Shown::Containers), containers);
    assert_eq!(
        told_version(&changed, &Shown::Containers).as_deref(),
        read.version(&Shown::Containers),
        "the version of the containers the read served"
    );
    clock.abort();
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn tells_the_containers_at_the_version_the_reads_serve_while_hangar_yml_does_not_read()
-> quoll::Result<()> {
    let fixture = Fixture::new();
    let (daemon, docker_host, events) = FakeDaemon::serve().await;
    let (server, app) = fixture.serve(docker(&docker_host)).await;
    let api = server.api();
    let clock = advancing_clock(FINE);

    app.start().await;

    let mut changes = follow(&api, false).await;
    let state = told_each(&mut changes, &[Shown::Containers]).await;
    let file = fixture.data.join("app-store/config/hangar.yml");
    let source = fs::read_to_string(&file).expect("read");

    // Not YAML: the reads serve the apps last read whole, which is no change.
    fs::write(&file, "categories: [").expect("written");

    let broken = told(&mut changes, Duration::from_secs(2)).await;

    assert!(of(&broken, &Shown::Containers).is_empty(), "{broken:?}");
    assert_eq!(
        api.docker().projects().await?.version(&Shown::Containers),
        told_version(&state, &Shown::Containers).as_deref(),
        "the apps kept"
    );

    // A container stops meanwhile: told at the version of the read that shows it.
    daemon.set_state(&alpha_id(), "exited");
    events.send(alpha_died()).expect("the daemon follows");

    let stopped = told(&mut changes, Duration::from_secs(2)).await;
    let read = api.docker().projects().await?;

    assert_eq!(
        of(&stopped, &Shown::Containers),
        [change(Shown::Containers, false)]
    );
    assert_eq!(read.value[0].running_count, 0, "the read shows the change");
    assert_eq!(
        told_version(&stopped, &Shown::Containers).as_deref(),
        read.version(&Shown::Containers)
    );
    fs::write(&file, source).expect("written");
    clock.abort();
    Ok(())
}

#[tokio::test]
async fn tells_nothing_of_a_change_to_an_app_that_is_not_installed() -> quoll::Result<()> {
    let fixture = Fixture::new();
    let (_daemon, docker_host, _events) = FakeDaemon::serve().await;
    let (server, _) = fixture.serve(docker(&docker_host)).await;
    let api = server.api();
    let before = api.docker().projects().await?;
    let mut changes = follow(&api, false).await;
    let _state = told(&mut changes, Duration::from_millis(500)).await;

    fs::write(
        fixture.data.join("app-store/store/beta/compose.yml"),
        "x-hangar:\n  icon: beta.svg\nservices:\n  web:\n    image: nginx:alpine\n",
    )
    .expect("written");

    let edited = told(&mut changes, Duration::from_secs(2)).await;

    assert!(of(&edited, &Shown::Containers).is_empty(), "{edited:?}");
    assert_eq!(
        api.docker().projects().await?.version(&Shown::Containers),
        before.version(&Shown::Containers),
        "what the reads answer is the same"
    );
    Ok(())
}
