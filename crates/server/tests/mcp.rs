//! The MCP endpoint at `/mcp`, on the real server served on port 0 and called by reqwest as an agent calls it: its
//! instructions, its tools against their snapshot, the session or the token they take, the origin check around them,
//! the page beside them, and a compose batch that goes on once its window is read. Its `docker` is a fake one first in
//! the runtime's `PATH`, on a fake daemon served on port 0 too.

#![cfg(unix)]

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::Json;
use axum::extract::Query;
use axum::routing::get;
use cookie::Cookie;
use hangar_core::{Docker, PasswordHash, Runtime, TokenHash};
use hangar_server::{App, Settings};
use http::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, COOKIE, LOCATION, ORIGIN, SET_COOKIE};
use http::{HeaderName, StatusCode};
use reqwest::redirect::Policy;
use serde_json::{Value, json};

const URL: &str = "https://hangar.example.com";
const STORE_URL: &str = "https://example.com/store.git";
const SNAPSHOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/mcp.snapshot.json");
/// Ana's token, whose hash `hangar.yml` holds.
const TOKEN: &str = "hgr_ana-token";

/// The fake `docker`: it says it works, then holds until the file `HANGAR_TEST_RELEASE` exists, its child's wait and
/// not the test's, and ends well.
const FAKE_DOCKER: &str = r#"#!/bin/sh
echo "working" >&2
while [ ! -e "$HANGAR_TEST_RELEASE" ]; do sleep 0.01; done
echo "done" >&2
"#;

/// A data directory with a store of one app, `alpha`, installed, and Ana in `hangar.yml`, with a password and a token;
/// the fake `docker`.
struct Fixture {
    dir: tempfile::TempDir,
    data: PathBuf,
    release: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let data = dir.path().join("data");
        let store = data.join("app-store");
        let app = store.join("store/alpha");
        let bin = dir.path().join("bin");
        let hash = PasswordHash::new("correct horse").expect("hashed");
        let token_hash = TokenHash::of(TOKEN);

        fs::create_dir_all(store.join(".git")).expect("created");
        fs::create_dir_all(store.join("config")).expect("created");
        fs::create_dir_all(&app).expect("created");
        fs::create_dir_all(data.join("app-installed")).expect("created");
        fs::create_dir_all(&bin).expect("created");
        fs::write(
            app.join("compose.yml"),
            "services:\n  web:\n    image: nginx\n",
        )
        .expect("written");
        std::os::unix::fs::symlink(&app, data.join("app-installed/alpha")).expect("linked");
        fs::write(
            store.join("config/hangar.yml"),
            format!(
                "categories: []\nusers:\n  - {{ name: Ana, email: ana@example.com, passwordHash: '{hash}', tokenHash: '{token_hash}' }}\n"
            ),
        )
        .expect("written");
        fs::write(bin.join("docker"), FAKE_DOCKER).expect("written");
        fs::set_permissions(bin.join("docker"), fs::Permissions::from_mode(0o755))
            .expect("made executable");

        Self {
            release: dir.path().join("release"),
            dir,
            data,
        }
    }

    /// Writes `hangar.yml` again with no user, by hand: the server reads it again at the watcher's event.
    fn remove_users(&self) {
        fs::write(
            self.data.join("app-store/config/hangar.yml"),
            "categories: []\n",
        )
        .expect("written");
    }

    /// Lets the fake `docker` end.
    fn release(&self) {
        fs::write(&self.release, "").expect("written");
    }

    /// Serves the server on port 0, with the page of `page` if any, on a fake daemon; and signs Ana in.
    async fn serve(&self, page: Option<&Path>) -> Server {
        let data = self.data.to_str().expect("UTF-8").to_owned();
        let page = page.map(|page| page.to_str().expect("UTF-8").to_owned());
        let settings = Settings::read(|name| match name {
            "HANGAR_DATA_DIR" => Some(data.clone()),
            "HANGAR_STORE_URL" => Some(STORE_URL.to_owned()),
            "DOMAIN" => Some("example.com".to_owned()),
            "HANGAR_URL" => Some(URL.to_owned()),
            "HANGAR_SECRET" => Some("0123456789abcdef0123456789abcdef".to_owned()),
            "HANGAR_PAGE_DIR" => page.clone(),
            _ => None,
        })
        .expect("the settings are valid");
        let path = std::env::var("PATH").unwrap_or_default();
        let bin = self.dir.path().join("bin");
        let runtime = Runtime::new().envs([
            ("PATH", format!("{}:{path}", bin.display())),
            ("HANGAR_TEST_RELEASE", self.release.display().to_string()),
        ]);
        let docker = Docker::with_host(&daemon().await).expect("a client");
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

        Server {
            url,
            cookie: format!("{}={}", cookie.name(), cookie.value()),
        }
    }
}

/// The full id of the container of `alpha`.
fn alpha_id() -> String {
    "a".repeat(64)
}

/// The line `number` of the log of `alpha`'s container, from 1, of 250.
fn log_line(number: usize) -> String {
    format!("2026-11-26T10:00:00.000000000Z line {number}")
}

/// A daemon of one container, `alpha`'s, whose log has 250 lines and whose events never come; the URL of
/// `DOCKER_HOST`.
async fn daemon() -> String {
    let container = json!({
        "Id": alpha_id(),
        "Names": ["/alpha-web-1"],
        "Image": "nginx",
        "ImageID": "sha256:nginx",
        "State": "running",
        "Status": "Up 2 minutes",
        "Labels": {
            "com.docker.compose.project": "alpha",
            "com.docker.compose.service": "web",
            "com.docker.compose.container-number": "1",
        },
        "Ports": [],
    });
    let logs = |Query(query): Query<HashMap<String, String>>| async move {
        let tail = query
            .get("tail")
            .and_then(|tail| tail.parse().ok())
            .unwrap_or(250_usize)
            .min(250);
        let lines: String = (251 - tail..=250)
            .map(|number| format!("{}\n", log_line(number)))
            .collect();

        ([(CONTENT_TYPE, "application/vnd.docker.raw-stream")], lines)
    };
    let router = axum::Router::new()
        .route(
            "/v1.44/containers/json",
            get(move || async move { Json(vec![container]) }),
        )
        .route("/v1.44/containers/{id}/logs", get(logs))
        .route("/v1.44/events", get(futures::future::pending::<()>));

    quoll::test::spawn(router)
        .await
        .replace("http://", "tcp://")
}

/// The server of a test, and the session of its user.
struct Server {
    url: String,
    cookie: String,
}

impl Server {
    /// A `POST /mcp` of the JSON-RPC message `body`, with `headers` beside those MCP's streamable HTTP asks for.
    async fn mcp(&self, body: &Value, headers: &[(HeaderName, &str)]) -> Answer {
        let mut request = http_client()
            .post(format!("{}/mcp", self.url))
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "application/json, text/event-stream")
            .header("mcp-protocol-version", "2025-11-25")
            .json(body);

        for (name, value) in headers {
            request = request.header(name, *value);
        }

        let response = request.send().await.expect("the server answers");

        Answer {
            status: response.status(),
            text: response.text().await.expect("a body"),
        }
    }

    /// A call of the tool `name` with `arguments`, signed in, with no `Origin`, as Claude Code sends it.
    async fn call(&self, name: &str, arguments: Value) -> Answer {
        self.mcp(&call(name, arguments), &[(COOKIE, &self.cookie)])
            .await
    }

    /// A call of the tool `name` with `arguments` and `Authorization: Bearer <token>`, as an agent sends it.
    async fn call_with_token(&self, name: &str, arguments: Value, token: &str) -> Answer {
        let authorization = format!("Bearer {token}");

        self.mcp(&call(name, arguments), &[(AUTHORIZATION, &authorization)])
            .await
    }
}

/// What `/mcp` answered.
struct Answer {
    status: StatusCode,
    text: String,
}

impl Answer {
    /// The JSON-RPC message that answers the request: the one with an id of the events' `data:` lines.
    fn message(&self) -> Value {
        self.text
            .lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .filter_map(|data| serde_json::from_str::<Value>(data.trim()).ok())
            .find(|message| message.get("id").is_some())
            .unwrap_or_else(|| panic!("no JSON-RPC answer in {}: {}", self.status, self.text))
    }

    /// Whether the tool call failed, and its text, as JSON.
    fn result(&self) -> (bool, Value) {
        let message = self.message();
        let result = &message["result"];
        let text = result["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("a tool's result: {message}"));

        (
            result["isError"] == true,
            serde_json::from_str(text).expect("the text is JSON"),
        )
    }
}

/// The JSON-RPC request of a call of the tool `name` with `arguments`.
fn call(name: &str, arguments: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": { "name": name, "arguments": arguments },
    })
}

/// A client that reads redirects rather than follow them.
fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(Policy::none())
        .build()
        .expect("a client")
}

#[tokio::test]
async fn the_tools_are_the_snapshot() {
    let fixture = Fixture::new();
    let server = fixture.serve(None).await;

    let answer = server
        .mcp(
            &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
            &[],
        )
        .await;
    let tools = answer.message()["result"]["tools"].clone();
    let written = serde_json::to_string_pretty(&tools).expect("JSON") + "\n";

    if std::env::var_os("SNAPSHOT").is_some_and(|value| value == "overwrite") {
        fs::write(SNAPSHOT, &written).expect("the snapshot is written");
        return;
    }

    let snapshot = fs::read_to_string(SNAPSHOT)
        .expect("the snapshot is there: write it with SNAPSHOT=overwrite");
    let expected: Value = serde_json::from_str(&snapshot).expect("the snapshot is JSON");

    assert!(
        tools == expected,
        "the tools are not the snapshot: run `SNAPSHOT=overwrite cargo test -p hangar-server --test mcp` and review \
         its diff"
    );
}

#[tokio::test]
async fn initialize_tells_an_agent_where_a_batch_ends_and_how_to_sign_in() {
    let fixture = Fixture::new();
    let server = fixture.serve(None).await;

    let answer = server
        .mcp(
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-11-25",
                    "capabilities": {},
                    "clientInfo": { "name": "test", "version": "1.0.0" },
                },
            }),
            &[],
        )
        .await;
    let message = answer.message();
    let instructions = message["result"]["instructions"]
        .as_str()
        .unwrap_or_else(|| panic!("instructions in {message}"));

    assert!(
        instructions.starts_with("Hangar runs the apps"),
        "{instructions}"
    );
    assert!(instructions.contains("`compose_batches`"), "{instructions}");
    assert!(
        instructions.contains("`Authorization: Bearer <token>`"),
        "{instructions}"
    );
}

#[tokio::test]
async fn a_tool_answers_a_user_signed_in_with_the_session_cookie() {
    let fixture = Fixture::new();
    let server = fixture.serve(None).await;

    let (is_error, status) = server.call("store_status", json!({})).await.result();

    assert!(!is_error, "{status}");
    assert_eq!(status["url"], STORE_URL);
}

#[tokio::test]
async fn a_tool_answers_a_user_s_token() {
    let fixture = Fixture::new();
    let server = fixture.serve(None).await;

    let (is_error, status) = server
        .call_with_token("store_status", json!({}), TOKEN)
        .await
        .result();

    assert!(!is_error, "{status}");
    assert_eq!(status["url"], STORE_URL);
}

#[tokio::test]
async fn a_tool_called_with_no_credential_is_a_tool_error_of_the_routes_401() {
    let fixture = Fixture::new();
    let server = fixture.serve(None).await;

    let answer = server.mcp(&call("store_status", json!({})), &[]).await;
    let (is_error, problem) = answer.result();

    assert_eq!(answer.status, StatusCode::OK);
    assert!(is_error);
    assert_eq!(problem["status"], 401);
    assert_eq!(
        problem["detail"],
        "the request carries no credential, which this route takes"
    );
}

#[tokio::test]
async fn a_tool_called_with_a_token_that_is_no_user_s_is_a_tool_error_of_the_routes_401() {
    let fixture = Fixture::new();
    let server = fixture.serve(None).await;

    let (is_error, problem) = server
        .call_with_token("store_status", json!({}), "hgr_another-token")
        .await
        .result();

    assert!(is_error);
    assert_eq!(problem["status"], 401);
    assert_eq!(problem["type"], "/problems/auth.unknown_token");
}

#[tokio::test]
async fn the_token_of_a_user_removed_from_hangar_yml_by_hand_is_refused_once_the_watcher_sees_it() {
    let fixture = Fixture::new();
    let server = fixture.serve(None).await;

    let (is_error, _) = server
        .call_with_token("store_status", json!({}), TOKEN)
        .await
        .result();

    assert!(!is_error);

    fixture.remove_users();

    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let problem = loop {
        let (is_error, problem) = server
            .call_with_token("store_status", json!({}), TOKEN)
            .await
            .result();

        if is_error {
            break problem;
        }

        assert!(
            std::time::Instant::now() < deadline,
            "the token is refused within 5 s"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    };

    assert_eq!(problem["status"], 401);
    assert_eq!(problem["type"], "/problems/auth.unknown_token");
}

#[tokio::test]
async fn a_call_from_a_foreign_origin_is_refused_and_one_from_hangar_url_or_none_passes() {
    let fixture = Fixture::new();
    let server = fixture.serve(None).await;
    let store_status = call("store_status", json!({}));

    let foreign = server
        .mcp(
            &store_status,
            &[(COOKIE, &server.cookie), (ORIGIN, "https://evil.example")],
        )
        .await;
    let own = server
        .mcp(&store_status, &[(COOKIE, &server.cookie), (ORIGIN, URL)])
        .await;
    let none = server.mcp(&store_status, &[(COOKIE, &server.cookie)]).await;

    assert_eq!(foreign.status, StatusCode::FORBIDDEN);
    assert_eq!(own.status, StatusCode::OK);
    assert!(!own.result().0, "{}", own.text);
    assert_eq!(none.status, StatusCode::OK);
    assert!(!none.result().0, "{}", none.text);
}

#[tokio::test]
async fn a_route_left_out_is_an_unknown_tool() {
    let fixture = Fixture::new();
    let server = fixture.serve(None).await;

    let message = server.call("env_read", json!({})).await.message();

    assert_eq!(message["error"]["code"], -32602, "{message}");
    assert_eq!(message["error"]["message"], "Unknown tool: env_read");
}

#[tokio::test]
async fn docker_logs_takes_a_tail_and_answers_the_newest_lines() {
    let fixture = Fixture::new();
    let server = fixture.serve(None).await;

    let (is_error, window) = server
        .call(
            "docker_logs",
            json!({ "project": "alpha", "container": &alpha_id()[..12], "tail": 3 }),
        )
        .await
        .result();

    assert!(!is_error, "{window}");
    assert_eq!(
        window,
        json!({
            "items": [
                { "kind": "line", "line": log_line(248) },
                { "kind": "line", "line": log_line(249) },
                { "kind": "line", "line": log_line(250) },
                { "kind": "end" },
            ],
            "ended": true,
        })
    );
}

#[tokio::test]
async fn compose_run_answers_a_window_and_the_batch_goes_on() {
    let fixture = Fixture::new();
    let server = fixture.serve(None).await;

    // The fake `docker` holds: the window ends on its items, the batch still running.
    let (is_error, window) = server
        .call(
            "compose_run",
            json!({
                "body": { "action": { "operation": "restart" }, "apps": ["alpha"] },
                "max_items": 2,
            }),
        )
        .await
        .result();

    assert!(!is_error, "{window}");
    assert_eq!(window["ended"], false);
    assert_eq!(window["items"][0]["kind"], "batch");
    assert_eq!(
        window["items"][1],
        json!({ "kind": "started", "app": "alpha" })
    );

    let id = window["items"][0]["id"].clone();
    let (_, batches) = server.call("compose_batches", json!({})).await.result();
    let listed = batches["value"]
        .as_array()
        .expect("the batches")
        .iter()
        .find(|batch| batch["id"] == id)
        .cloned()
        .expect("the batch is listed");

    assert_eq!(listed["report"], Value::Null, "it runs: {listed}");

    fixture.release();

    let (_, output) = server
        .call(
            "compose_output",
            json!({ "id": id, "max_items": 100, "max_seconds": 30 }),
        )
        .await
        .result();
    let items = output["items"].as_array().expect("the items");

    assert_eq!(output["ended"], true, "{output}");
    assert_eq!(
        items.last().expect("an end"),
        &json!({ "kind": "end", "apps": [{ "app": "alpha", "status": "succeeded", "error": null }] })
    );
}

#[tokio::test]
async fn the_endpoint_is_served_beside_the_page_not_as_the_pages_index() {
    let fixture = Fixture::new();
    let page = tempfile::tempdir().expect("a temporary directory");

    fs::write(
        page.path().join("index.html"),
        "<!doctype html><div id=\"root\"></div>",
    )
    .expect("written");

    let server = fixture.serve(Some(page.path())).await;

    let listed = server
        .mcp(
            &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
            &[],
        )
        .await;
    let browsed = http_client()
        .get(format!("{}/mcp", server.url))
        .header(ACCEPT, "text/html")
        .send()
        .await
        .expect("the server answers");
    let slashed = http_client()
        .get(format!("{}/mcp/", server.url))
        .send()
        .await
        .expect("the server answers");

    assert_eq!(listed.status, StatusCode::OK);
    assert!(listed.message()["result"]["tools"].is_array());
    assert!(
        !browsed
            .text()
            .await
            .expect("a body")
            .contains("<div id=\"root\">"),
        "a GET of /mcp is no page"
    );
    assert_eq!(slashed.status(), StatusCode::MOVED_PERMANENTLY);
    assert_eq!(slashed.headers()[LOCATION], "/mcp");
}
