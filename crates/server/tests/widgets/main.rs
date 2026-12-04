//! The widgets' and their services' routes, served on port 0 and called with a session by the client of the contract
//! and by reqwest, on fake services served on port 0 too, whose answers each test writes.

mod backrest;
mod beszel;
mod finnhub;
mod forgejo;
mod frigate;
mod github;
mod gluetun;
mod jellyfin;
mod miniflux;
mod tcg_collector;

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use axum::http::HeaderMap;
use cookie::Cookie;
use futures::StreamExt;
use hangar_api::Changes as _;
use hangar_api::WidgetType;
use hangar_api::Widgets as _;
use hangar_api::{
    Api, ApiClient, Change, Config as _, ConfigSource, Env as _, EnvChanges, ErrorCode, Follow,
    Session, Shown, Versioned, WidgetPlacement,
};
use hangar_core::{Docker, PasswordHash};
use hangar_server::{App, Settings};
use http::StatusCode;
use http::header::{COOKIE, ORIGIN, SET_COOKIE};
use serde_json::{Value, json};
use tokio::sync::Notify;

const URL: &str = "https://hangar.example.com";

/// An address nothing answers: the discard port, which no test serves on.
const NOTHING: &str = "http://127.0.0.1:9";

/// A data directory whose store's `hangar.yml` places the widgets a test writes, its apps and its `.env.global`.
struct Fixture {
    _dir: tempfile::TempDir,
    data: PathBuf,
}

impl Fixture {
    /// A store whose `hangar.yml` places `widgets`, the lines of its `widgets:`, and signs Ana in.
    fn new(widgets: &str) -> Self {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let data = dir.path().join("data");
        let store = data.join("app-store");

        fs::create_dir_all(store.join(".git")).expect("created");
        fs::create_dir_all(store.join("config")).expect("created");
        fs::create_dir_all(store.join("store")).expect("created");

        let hash = PasswordHash::new("correct horse").expect("hashed");

        fs::write(
            store.join("config/hangar.yml"),
            format!(
                "categories: []\nusers:\n  - {{ name: Ana, email: ana@example.com, passwordHash: '{hash}' }}\n\
                 widgets:\n{widgets}"
            ),
        )
        .expect("written");

        Self { _dir: dir, data }
    }

    /// Adds the app `id` to the store, its `compose.yml` holding `compose`.
    fn app(&self, id: &str, compose: &str) -> &Self {
        let folder = self.data.join("app-store/store").join(id);

        fs::create_dir_all(&folder).expect("created");
        fs::write(folder.join("compose.yml"), compose).expect("written");

        self
    }

    /// Writes `.env.global`.
    fn env(&self, variables: &str) -> &Self {
        fs::write(self.data.join(".env.global"), variables).expect("written");

        self
    }

    /// The server, served on port 0, with Ana signed in.
    async fn serve(&self) -> Server {
        self.serve_with(&[], |_| ()).await
    }

    /// The server of the settings that `variables` add to the environment and that `change` makes, served on port 0,
    /// with Ana signed in.
    async fn serve_with(
        &self,
        variables: &[(&str, &str)],
        change: impl FnOnce(&mut Settings),
    ) -> Server {
        let data = self.data.to_str().expect("UTF-8").to_owned();
        let mut settings = Settings::read(|name| match name {
            "HANGAR_DATA_DIR" => Some(data.clone()),
            "HANGAR_STORE_URL" => Some("https://example.com/store.git".to_owned()),
            "DOMAIN" => Some("example.com".to_owned()),
            "HANGAR_URL" => Some(URL.to_owned()),
            "HANGAR_SECRET" => Some("0123456789abcdef0123456789abcdef".to_owned()),
            other => variables
                .iter()
                .find(|(variable, _)| *variable == other)
                .map(|(_, value)| (*value).to_owned()),
        })
        .expect("the settings are valid");

        change(&mut settings);

        // No widget asks the daemon: Docker's stats are read from the Docker routes.
        let docker = Docker::with_host("tcp://127.0.0.1:9").expect("a client");
        let app = App::new(&settings, docker).await;
        let router = hangar_server::server(&settings).into_router(hangar_server::router(app));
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

        Server {
            url,
            cookie: format!("{}={}", cookie.name(), cookie.value()),
        }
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

    /// Once the server reads `value` for `name` in `.env.global`, written by hand: its values are reloaded at the end
    /// of the watcher's burst, and a card loaded before reads the file as it was.
    async fn sees_env(&self, name: &str, value: &str) {
        seen("a variable written by hand", || async {
            self.api()
                .env()
                .read()
                .await
                .expect("read")
                .variables
                .get(name)
                .is_some_and(|read| read == value)
        })
        .await;
    }

    /// Sets `name` to `value` in `.env.global`, as the page's editor of the global environment does.
    async fn save_env(&self, name: &str, value: &str) {
        self.api()
            .env()
            .save(&EnvChanges {
                updates: [(name.to_owned(), value.to_owned())].into(),
                remove: Vec::new(),
            })
            .await
            .expect("saved");
    }

    /// Saves `hangar.yml` with `widgets`, the lines of its `widgets:`, as the page's editor does: its users as they
    /// are, so that Ana's session stays.
    async fn save_widgets(&self, widgets: &str) {
        let api = self.api();
        let source = api.config().read().await.expect("read").source;
        let (head, _) = source.split_once("widgets:\n").expect("a widgets: section");

        api.config()
            .save(&ConfigSource {
                source: format!("{head}widgets:\n{widgets}"),
            })
            .await
            .expect("saved");
    }

    /// The placements, in their order.
    async fn placements(&self) -> Vec<WidgetPlacement> {
        self.api()
            .widgets()
            .placements()
            .await
            .expect("the placements")
    }

    /// The key of the placement of `widget`, its `type`, the first one.
    async fn key(&self, widget: &str) -> String {
        self.placements()
            .await
            .into_iter()
            .find(|placement| serde_json::to_value(placement.widget).expect("JSON") == widget)
            .unwrap_or_else(|| panic!("{widget} is placed"))
            .key
    }

    /// `GET path`'s status, headers and body.
    async fn get(&self, path: &str) -> (StatusCode, HeaderMap, Vec<u8>) {
        let response = reqwest::Client::new()
            .get(format!("{}{path}", self.url))
            .header(COOKIE, &self.cookie)
            .send()
            .await
            .expect("the server answers");
        let status = response.status();
        let headers = response.headers().clone();
        let body = response.bytes().await.expect("a body").to_vec();

        (status, headers, body)
    }

    /// Reads the card of `service` placed as `key` through its route, with `query`, as the page writes its read, then
    /// opens a follow stream of the card with `read`, its JSON as the page sends it, and checks the stream tells it at
    /// its open with no call of the service, which `calls` counts, then calls it at 9/10 of the default `ttl` of 30
    /// minutes: the body's read makes the key the route's query made, kept fresh, and reloaded as it is followed. A
    /// follower of another key would load it at once, or call nothing at all when its read asks no part, as a
    /// misspelt field read as its default.
    async fn follows_the_card_its_route_reads(
        &self,
        service: &str,
        key: &str,
        query: &str,
        read: Value,
        calls: impl Fn() -> usize,
    ) {
        let (status, _, body) = self
            .get(&format!("/api/services/{service}/{key}?{query}"))
            .await;

        assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));

        let read_calls = calls();

        let request: Follow = serde_json::from_value(json!({
            "cards": [{ "service": service, "widget": key, "read": read }],
        }))
        .expect("a body the page sends");
        let mut changes = self
            .api()
            .changes()
            .follow(&request)
            .await
            .expect("followed");
        let shown = Shown::Card {
            service: service.to_owned(),
            widget: key.to_owned(),
        };
        let read: Versioned<Value> = serde_json::from_slice(&body).expect("a versioned card");
        let card = Change {
            version: read.version(&shown).map(str::to_owned),
            shown,
            failing: false,
        };

        assert!(card.version.is_some(), "the read gives the card's version");
        assert_eq!(
            card_change(&mut changes).await,
            card,
            "the card at the version its route read"
        );
        assert_eq!(calls(), read_calls, "the card its route read, kept");

        advance(Duration::from_secs(27 * 60)).await;
        tokio::time::timeout(Duration::from_secs(5), async {
            while calls() == read_calls {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("reloaded at 9/10 of its ttl, as it is followed");
    }

    /// The code of the problem `GET path` answers, and its status.
    async fn problem(&self, path: &str) -> (StatusCode, Option<String>) {
        let (status, _, body) = self.get(path).await;
        let problem: Value = serde_json::from_slice(&body).expect("a problem");
        let code = problem["type"]
            .as_str()
            .and_then(|kind| kind.strip_prefix(ErrorCode::PROBLEM_TYPE_PREFIX))
            .map(str::to_owned);

        (status, code)
    }
}

/// The next change of a card that `changes` tells, within 5 s: the stream tells the batches too, as every stream does.
async fn card_change(changes: &mut quoll::Events<Change>) -> Change {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let change = changes
                .next()
                .await
                .expect("the stream goes on")
                .expect("a change");

            if matches!(change.shown, Shown::Card { .. }) {
                return change;
            }
        }
    })
    .await
    .expect("a change of a card within 5 s")
}

/// The changes of cards that `changes` tells within `wait`, of the clock that runs.
async fn card_changes(changes: &mut quoll::Events<Change>, wait: Duration) -> Vec<Change> {
    let mut told = Vec::new();
    let _ = tokio::time::timeout(wait, async {
        while let Some(change) = changes.next().await {
            let change = change.expect("a change");

            if matches!(change.shown, Shown::Card { .. }) {
                told.push(change);
            }
        }
    })
    .await;

    told
}

/// How many times a fake service was called, which a test may wait on.
#[derive(Debug, Clone, Default)]
struct Calls(Arc<Counted>);

#[derive(Debug, Default)]
struct Counted {
    count: AtomicUsize,
    changed: Notify,
}

impl Calls {
    fn count(&self) {
        self.0.count.fetch_add(1, Ordering::SeqCst);
        self.0.changed.notify_waiters();
    }

    fn get(&self) -> usize {
        self.0.count.load(Ordering::SeqCst)
    }

    /// Once `count` calls were made, however many there were before.
    async fn reached(&self, count: usize) {
        loop {
            let changed = self.0.changed.notified();
            let mut changed = std::pin::pin!(changed);

            changed.as_mut().enable();

            if self.get() >= count {
                return;
            }

            changed.await;
        }
    }
}

/// `router`, each call it answers counted in `calls`.
fn counted(router: axum::Router, calls: &Calls) -> axum::Router {
    let calls = calls.clone();

    router.layer(axum::middleware::from_fn(
        move |request: axum::extract::Request, next: axum::middleware::Next| {
            let calls = calls.clone();

            async move {
                calls.count();

                next.run(request).await
            }
        },
    ))
}

/// Whether a fake service is down, as a test sets it, and how many calls it failed since: a fake asks it for the same
/// calls in each read of a card, so that each reload fails as many.
#[derive(Debug, Clone, Default)]
struct Down {
    is_down: Arc<AtomicBool>,
    failed: Calls,
}

impl Down {
    fn set(&self) {
        self.is_down.store(true, Ordering::SeqCst);
    }

    /// Answers again.
    fn clear(&self) {
        self.is_down.store(false, Ordering::SeqCst);
    }

    /// Whether a call fails, counted when it does.
    fn fails(&self) -> bool {
        let fails = self.is_down.load(Ordering::SeqCst);

        if fails {
            self.failed.count();
        }

        fails
    }

    /// Once the service failed `count` calls.
    async fn failed(&self, count: usize) {
        self.failed.reached(count).await;
    }
}

/// Moves tokio's clock `by` at once, the one a card's `ttl` is counted on and the server runs on, in the test's
/// runtime, then lets it run again: a clock left paused would jump to the next timer whenever the runtime waits on a
/// socket, as the 10 seconds a call is given.
async fn advance(by: Duration) {
    tokio::time::pause();
    tokio::time::advance(by).await;
    tokio::time::resume();
}

/// Reads a card past its `ttl`, `read`, once `down` makes `per_reload` calls of each reload fail, and checks each read
/// gives `card`, until the service is called by a second reload. The cache starts no load while one runs, and none
/// within the `ttl` of a load that passed: the second reload proves the first ended, and failed.
async fn keeps_through_a_failed_reload<T, F, Fut>(
    down: &Down,
    per_reload: usize,
    ttl: Duration,
    card: &T,
    read: F,
) where
    T: PartialEq + std::fmt::Debug,
    F: Fn() -> Fut,
    Fut: Future<Output = quoll::Result<T>>,
{
    let failed = |count, within| tokio::time::timeout(within, down.failed(count));

    down.set();
    advance(ttl + Duration::from_secs(1)).await;
    assert_eq!(
        &read().await.expect("served"),
        card,
        "past its ttl, at once"
    );
    failed(per_reload, Duration::from_secs(5))
        .await
        .expect("the reload calls the service");

    // A read that comes before the first reload ended joins it: the next one tries again.
    for _ in 0..50 {
        // Past the 2 seconds the cache waits after a failed reload.
        advance(Duration::from_secs(3)).await;
        assert_eq!(
            &read().await.expect("served"),
            card,
            "kept whole through the failed reload"
        );

        if failed(2 * per_reload, Duration::from_millis(100))
            .await
            .is_ok()
        {
            return;
        }
    }

    panic!("no reload after the first: it passed, or never ended");
}

#[tokio::test]
async fn the_widget_routes_take_a_session() {
    let fixture = Fixture::new("  - { type: clock, column: 1 }\n");
    let server = fixture.serve().await;

    for path in [
        "/api/widgets",
        "/api/services/backrest/clock-1",
        "/api/services/beszel/clock-1",
        "/api/services/finnhub/clock-1",
        "/api/services/forgejo/clock-1",
        "/api/services/frigate/clock-1",
        "/api/services/github/clock-1",
        "/api/services/gluetun/clock-1",
        "/api/services/jellyfin/clock-1",
        "/api/services/miniflux/clock-1",
        "/api/services/tcg-collector/clock-1",
        "/api/services/images/clock-1/poster.a",
    ] {
        let response = reqwest::get(format!("{}{path}", server.url))
            .await
            .expect("the server answers");

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
    }
}

#[tokio::test]
async fn refuses_a_follow_stream_of_more_cards_than_it_follows() {
    let fixture = Fixture::new("");
    let server = fixture.serve().await;
    let opened = |count: usize| {
        let card =
            json!({ "service": "gluetun", "widget": "nowhere", "read": { "publicIp": true } });
        let body = json!({ "cards": vec![card; count] });
        let server = &server;

        async move {
            reqwest::Client::new()
                .post(format!("{}/api/follow", server.url))
                .header(COOKIE, &server.cookie)
                .header(ORIGIN, URL)
                .json(&body)
                .send()
                .await
                .expect("the server answers")
                .status()
        }
    };

    assert_eq!(opened(Follow::MOST_CARDS).await, StatusCode::OK);
    assert_eq!(
        opened(Follow::MOST_CARDS + 1).await,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn lists_the_placements_in_their_order_with_their_column_and_link() {
    let fixture = Fixture::new(
        "  - { type: clock, column: 1 }\n  - { type: frigate-events, column: 3 }\n  - { type: frigate-events, \
         column: 2, link: 'https://cameras.example.com' }\n  - { type: github-releases, column: 2, repositories: \
         [4thlabs/hangar] }\n",
    );

    fixture.app(
        "frigate",
        "services:\n  frigate:\n    image: frigate\n    container_name: frigate-nvr\n",
    );

    let placements = fixture.serve().await.placements().await;
    let summary: Vec<_> = placements
        .iter()
        .map(|placement| {
            (
                serde_json::to_value(placement.widget).expect("JSON"),
                placement.column,
                placement.link.as_deref(),
            )
        })
        .collect();

    assert_eq!(
        summary,
        [
            (json!("clock"), 1, None),
            (
                json!("frigate-events"),
                3,
                Some("https://frigate-nvr.example.com")
            ),
            (
                json!("frigate-events"),
                2,
                Some("https://cameras.example.com")
            ),
            (json!("github-releases"), 2, None),
        ]
    );
    assert!(placements[1].key.starts_with("frigate-events-"));
    assert_ne!(placements[1].key, placements[2].key);
}

#[tokio::test]
async fn answers_404_for_a_key_placed_nowhere_or_that_of_a_widget_that_reads_no_service() {
    let fixture = Fixture::new(
        "  - { type: clock, column: 1 }\n  - { type: docker-general-stats, column: 1 }\n",
    );
    let server = fixture.serve().await;
    let placements = server.placements().await;

    for key in [
        "frigate-events-1".to_owned(),
        placements[0].key.clone(),
        placements[1].key.clone(),
    ] {
        assert_eq!(
            server
                .problem(&format!("/api/services/frigate/{key}?stats=true"))
                .await,
            (
                StatusCode::NOT_FOUND,
                Some("widgets.unknown_placement".to_owned())
            ),
            "{key}"
        );
    }
}

/// Waits until `check` holds, asked every 20 ms; panics, naming `what`, past 5 s: how long a change written outside the
/// server takes to be seen, at most.
async fn seen<F, Fut>(what: &str, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);

    while !check().await {
        assert!(
            tokio::time::Instant::now() < deadline,
            "{what} is not seen within 5 s"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// `hangar.yml` of `fixture`, edited by hand on the disk: `from` replaced by `to`.
fn edit_by_hand(fixture: &Fixture, from: &str, to: &str) {
    let file = fixture.data.join("app-store/config/hangar.yml");
    let source = fs::read_to_string(&file).expect("read");

    assert!(source.contains(from), "{source}");
    fs::write(&file, source.replace(from, to)).expect("written");
}

#[tokio::test]
async fn reads_hangar_yml_again_for_the_placements_once_it_changes_by_hand_or_by_hangar() {
    let fixture = Fixture::new("  - { type: clock, column: 1 }\n");
    let server = fixture.serve().await;
    let types = |placements: Vec<WidgetPlacement>| {
        placements
            .into_iter()
            .map(|placement| placement.widget)
            .collect::<Vec<_>>()
    };

    assert_eq!(types(server.placements().await), [WidgetType::Clock]);

    // Edited by hand: the watcher sees it.
    edit_by_hand(&fixture, "type: clock", "type: docker-general-stats");

    seen("a widget placed by hand", || async {
        types(server.placements().await) == [WidgetType::DockerGeneralStats]
    })
    .await;

    server
        .save_widgets("  - { type: clock, column: 1 }\n")
        .await;

    assert_eq!(
        types(server.placements().await),
        [WidgetType::Clock],
        "the next read sees the file Hangar saved, with no wait for the watcher"
    );
}
