//! The search palette's route, served on port 0 and called with a session by the client of the contract, on a daemon
//! that does not answer: the installed apps are read from the store alone.

#![cfg(unix)]

use std::fs;
use std::path::Path;

use cookie::Cookie;
use hangar_api::Spotlight as _;
use hangar_api::{Api, ApiClient, SpotlightApp};
use hangar_core::{Docker, PasswordHash, Runtime};
use hangar_server::{App, Settings};
use http::header::{COOKIE, ORIGIN, SET_COOKIE};
use serde_json::json;

const URL: &str = "https://hangar.example.com";

/// Writes a store of four apps under `data`: `vaultwarden`, served by the reverse proxy at its container's name, and
/// `jellyfin` and `pihole`, named in lowercase, which it does not serve, installed; `immich` not. Their ids sort them
/// otherwise than their names, which sort whatever their case.
fn write_store(data: &Path) {
    let store = data.join("app-store");

    fs::create_dir_all(store.join(".git")).expect("created");
    fs::create_dir_all(store.join("config")).expect("created");
    fs::create_dir_all(data.join("app-installed")).expect("created");

    for (app, compose, installed) in [
        (
            "vaultwarden",
            "x-hangar:\n  name: Vaultwarden\n  icon: vw.svg\nservices:\n  vaultwarden:\n    container_name: \
             bitwarden\n    labels:\n      - traefik.enable=true\n",
            true,
        ),
        ("jellyfin", "services: {}\n", true),
        (
            "pihole",
            "name: adguard home\nservices:\n  pihole:\n    image: adguard\n",
            true,
        ),
        ("immich", "services: {}\n", false),
    ] {
        let folder = store.join("store").join(app);

        fs::create_dir_all(&folder).expect("created");
        fs::write(folder.join("compose.yml"), compose).expect("written");

        if installed {
            std::os::unix::fs::symlink(&folder, data.join("app-installed").join(app))
                .expect("linked");
        }
    }

    let hash = PasswordHash::new("correct horse").expect("hashed");

    fs::write(
        store.join("config/hangar.yml"),
        format!("categories: []\nusers:\n  - {{ name: Ana, email: ana@example.com, passwordHash: '{hash}' }}\n"),
    )
    .expect("written");
}

/// Serves the server of the data directory `data` on port 0, on a daemon that does not answer; its URL.
async fn serve(data: &Path) -> String {
    let data = data.to_str().expect("UTF-8").to_owned();
    let settings = Settings::read(|name| match name {
        "HANGAR_DATA_DIR" => Some(data.clone()),
        "HANGAR_STORE_URL" => Some("https://example.com/store.git".to_owned()),
        "DOMAIN" => Some("example.com".to_owned()),
        "HANGAR_URL" => Some(URL.to_owned()),
        "HANGAR_SECRET" => Some("0123456789abcdef0123456789abcdef".to_owned()),
        _ => None,
    })
    .expect("the settings are valid");
    let docker = Docker::with_host("tcp://127.0.0.1:9").expect("a client");
    let app = App::with_runtime(&settings, Runtime::new(), docker).await;
    let router = hangar_server::server(&settings).into_router(hangar_server::router(app));

    quoll::test::spawn(router).await
}

/// The client of the contract of the server at `url`, with Ana's session.
async fn signed_in(url: &str) -> ApiClient {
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
        .build::<Api>(url)
        .expect("a client")
}

#[tokio::test]
async fn lists_the_installed_apps_by_name_with_the_url_of_those_the_proxy_serves() {
    let dir = tempfile::tempdir().expect("a temporary directory");

    write_store(dir.path());

    let api = signed_in(&serve(dir.path()).await).await;

    assert_eq!(
        api.spotlight().apps().await.expect("the apps"),
        [
            SpotlightApp {
                id: "pihole".to_owned(),
                name: "adguard home".to_owned(),
                icon: None,
                url: None,
            },
            SpotlightApp {
                id: "jellyfin".to_owned(),
                name: "Jellyfin".to_owned(),
                icon: None,
                url: None,
            },
            SpotlightApp {
                id: "vaultwarden".to_owned(),
                name: "Vaultwarden".to_owned(),
                icon: Some("vw.svg".to_owned()),
                url: Some("https://bitwarden.example.com".to_owned()),
            },
        ]
    );
}

#[tokio::test]
async fn lists_no_app_before_the_store_is_cloned() {
    let dir = tempfile::tempdir().expect("a temporary directory");

    write_store(dir.path());

    let api = signed_in(&serve(dir.path()).await).await;

    fs::remove_dir_all(dir.path().join("app-store/.git")).expect("removed");

    assert_eq!(api.spotlight().apps().await.expect("the apps"), []);
}

#[tokio::test]
async fn asks_for_a_session() {
    let dir = tempfile::tempdir().expect("a temporary directory");

    write_store(dir.path());

    let url = serve(dir.path()).await;
    let answer = reqwest::get(format!("{url}/api/spotlight/apps"))
        .await
        .expect("the server answers");

    assert_eq!(answer.status(), http::StatusCode::UNAUTHORIZED);
}
