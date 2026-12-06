//! Signing in by password, served on port 0 and called by reqwest: the session's cookie, what it lets through, and
//! what refuses it; and a user's token, as `Authorization: Bearer`.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use cookie::{Cookie, CookieJar, Key};
use hangar_core::{DataDir, PasswordHash, TokenHash, UserHashes};
use hangar_server::{App, Settings};
use http::StatusCode;
use http::header::{
    AUTHORIZATION, CONTENT_TYPE, COOKIE, ORIGIN, RETRY_AFTER, SET_COOKIE, WWW_AUTHENTICATE,
};
use serde_json::{Value, json};

const SECRET: &str = "0123456789abcdef0123456789abcdef";
const URL: &str = "https://hangar.example.com";
const SESSION: &str = "__Host-hangar-session";
/// Ana's token, whose hash `hangar.yml` holds.
const TOKEN: &str = "hgr_ana-token";

/// A data directory whose `hangar.yml` lists Ana, with a password and a token, and Bo, with neither.
fn data_dir() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let hash = PasswordHash::new("correct horse").expect("hashed");
    let token_hash = TokenHash::of(TOKEN);

    write_config(
        dir.path(),
        &format!(
            "categories: []\nusers:\n  - {{ name: Ana, email: ana@example.com, passwordHash: '{hash}', tokenHash: '{token_hash}' }}\n  - {{ name: Bo, email: bo@example.com }}\n"
        ),
    );
    dir
}

/// Writes `source` to the `hangar.yml` of the data directory at `root`, in a store cloned as far as the editor's save
/// asks.
fn write_config(root: &Path, source: &str) {
    let data_dir = DataDir::new(root).expect("a data directory");
    let file = data_dir.config_file();

    std::fs::create_dir_all(data_dir.store().join(".git")).expect("created");
    std::fs::create_dir_all(file.parent().expect("a folder")).expect("created");
    std::fs::write(file, source).expect("written");
}

/// Saves `source` as `hangar.yml` through the editor, signed in with `cookie`: the server reads the file again once
/// it writes it, and not after a hand edit.
async fn save_config(url: &str, cookie: &str, source: &str) {
    let saved = reqwest::Client::new()
        .put(format!("{url}/api/config"))
        .header(ORIGIN, URL)
        .header(COOKIE, cookie)
        .json(&json!({ "source": source }))
        .send()
        .await
        .expect("the server answers");

    assert_eq!(saved.status(), StatusCode::NO_CONTENT, "the file is saved");
}

/// Serves the server of the data directory at `root` on port 0, and gives its URL.
async fn serve(root: &Path) -> String {
    serve_at(root, URL).await
}

/// Serves the server of the data directory at `root`, its page at `page_url`, on port 0, and gives its URL.
async fn serve_at(root: &Path, page_url: &str) -> String {
    serve_with(root, page_url, UserHashes::default()).await
}

/// Serves the server of the data directory at `root` on port 0, its environment giving the hashes of `hashes`, and
/// gives its URL.
async fn serve_with_hashes(root: &Path, hashes: &[(&str, &str)]) -> String {
    serve_with(
        root,
        URL,
        UserHashes::from_variables(hashes.iter().copied()),
    )
    .await
}

/// Serves the server of the data directory at `root`, its page at `page_url` and the hashes of its environment
/// `hashes`, on port 0, and gives its URL.
async fn serve_with(root: &Path, page_url: &str, hashes: UserHashes) -> String {
    let page_url = page_url.to_owned();
    let root = root.to_str().expect("a UTF-8 path").to_owned();
    let settings = Settings::read(|name| match name {
        "HANGAR_DATA_DIR" => Some(root.clone()),
        "HANGAR_STORE_URL" => Some("https://example.com/store.git".to_owned()),
        "DOMAIN" => Some("example.com".to_owned()),
        "HANGAR_URL" => Some(page_url.clone()),
        "HANGAR_SECRET" => Some(SECRET.to_owned()),
        _ => None,
    })
    .expect("the settings are valid");
    let settings = Settings {
        user_hashes: hashes,
        ..settings
    };
    let router = hangar_server::server(&settings).into_router(
        hangar_server::router(App::new(&settings, docker()).await).expect("the tools are named"),
    );

    quoll::test::spawn(router).await
}

/// Signs in with `email` and `password`, from the page's origin.
async fn login(url: &str, email: &str, password: &str) -> reqwest::Response {
    reqwest::Client::new()
        .post(format!("{url}/api/auth/login"))
        .header(ORIGIN, URL)
        .json(&json!({ "email": email, "password": password }))
        .send()
        .await
        .expect("the server answers")
}

/// The `Cookie` header of the session `response` sets.
fn session_of(response: &reqwest::Response) -> String {
    let set_cookie = response
        .headers()
        .get_all(SET_COOKIE)
        .iter()
        .map(|value| value.to_str().expect("text"))
        .find(|value| value.starts_with(SESSION))
        .expect("the answer sets the session's cookie");
    let cookie = Cookie::parse(set_cookie).expect("a cookie");

    format!("{}={}", cookie.name(), cookie.value())
}

/// `GET /api/auth/session` with the `Cookie` header `cookie`.
async fn session(url: &str, cookie: &str) -> reqwest::Response {
    reqwest::Client::new()
        .get(format!("{url}/api/auth/session"))
        .header(COOKIE, cookie)
        .send()
        .await
        .expect("the server answers")
}

/// `GET` of the route `path` with `Authorization: Bearer <token>`.
async fn with_token(url: &str, path: &str, token: &str) -> reqwest::Response {
    reqwest::Client::new()
        .get(format!("{url}{path}"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .send()
        .await
        .expect("the server answers")
}

/// The length of the signature that prefixes the value of a cookie the `cookie` crate signs: a base64 HMAC-SHA256.
const SIGNATURE_LENGTH: usize = 44;

/// The first answer of `call` that is not a 200, asked every 20 ms: a change made by hand is read at the watcher's
/// event, within moments. Panics past 5 s.
async fn refused<F, Fut>(mut call: F) -> reqwest::Response
where
    F: FnMut() -> Fut,
    Fut: Future<Output = reqwest::Response>,
{
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);

    loop {
        let answer = call().await;

        if answer.status() != StatusCode::OK {
            return answer;
        }

        assert!(std::time::Instant::now() < deadline, "refused within 5 s");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

/// The session's cookie `real` with what it holds changed by `change`, then signed with `secret`, as the server
/// signs one: the test needs to know only the times of the session, not how its other fields are made.
fn forged(real: &str, secret: &str, change: impl FnOnce(&mut Value)) -> String {
    let value = real
        .strip_prefix(&format!("{SESSION}="))
        .expect("the session's cookie");
    let payload = URL_SAFE_NO_PAD
        .decode(&value[SIGNATURE_LENGTH..])
        .expect("base64url");
    let mut held: Value = serde_json::from_slice(&payload).expect("JSON");

    change(&mut held[1]);

    let mut jar = CookieJar::new();

    jar.signed_mut(&Key::derive_from(secret.as_bytes()))
        .add(Cookie::new(
            SESSION,
            URL_SAFE_NO_PAD.encode(held.to_string()),
        ));

    format!("{SESSION}={}", jar.get(SESSION).expect("signed").value())
}

/// Seconds since the epoch, `offset` seconds from now.
fn epoch(offset: i64) -> i64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("after the epoch")
        .as_secs();

    i64::try_from(now).expect("a time") + offset
}

const HOUR: i64 = 60 * 60;
const DAY: i64 = 24 * HOUR;

#[tokio::test]
async fn a_user_signs_in_with_their_password_and_their_session_names_them() {
    let dir = data_dir();
    let url = serve(dir.path()).await;

    let signed_in = login(&url, "ANA@example.com", "correct horse").await;

    assert_eq!(signed_in.status(), StatusCode::OK);

    let cookie = session_of(&signed_in);
    let set_cookie = signed_in.headers()[SET_COOKIE]
        .to_str()
        .expect("text")
        .to_owned();

    assert_eq!(
        signed_in.json::<Value>().await.expect("JSON"),
        json!({ "name": "Ana", "email": "ana@example.com" })
    );

    for attribute in [
        "HttpOnly",
        "Secure",
        "SameSite=Lax",
        "Path=/",
        "Max-Age=604800",
    ] {
        assert!(set_cookie.contains(attribute), "{set_cookie}");
    }

    let current = session(&url, &cookie).await;

    assert_eq!(current.status(), StatusCode::OK);
    assert!(
        current.headers().get(SET_COOKIE).is_none(),
        "a new session is not renewed"
    );
    assert_eq!(
        current.json::<Value>().await.expect("JSON"),
        json!({ "name": "Ana", "email": "ana@example.com" })
    );
}

#[tokio::test]
async fn a_wrong_password_an_unknown_email_and_a_user_without_one_are_refused_alike() {
    let dir = data_dir();
    let url = serve(dir.path()).await;

    for (email, password) in [
        ("ana@example.com", "wrong horse"),
        ("cy@example.com", "correct horse"),
        ("bo@example.com", "correct horse"),
    ] {
        let refused = login(&url, email, password).await;

        assert_eq!(refused.status(), StatusCode::UNAUTHORIZED, "{email}");
        assert!(refused.headers().get(SET_COOKIE).is_none(), "{email}");
        assert_eq!(refused.headers()[CONTENT_TYPE], "application/problem+json");

        let problem = refused.json::<Value>().await.expect("JSON");

        assert_eq!(problem["type"], "/problems/auth.invalid_credentials");
        assert_eq!(problem["detail"], "invalid email or password");
    }
}

#[tokio::test]
async fn ten_failures_refuse_an_email_for_a_while() {
    let dir = data_dir();
    let url = serve(dir.path()).await;

    for _ in 0..10 {
        assert_eq!(
            login(&url, "ana@example.com", "wrong horse").await.status(),
            StatusCode::UNAUTHORIZED
        );
    }

    let limited = login(&url, "ana@example.com", "correct horse").await;
    let retry_after: u64 = limited.headers()[RETRY_AFTER]
        .to_str()
        .expect("text")
        .parse()
        .expect("seconds");

    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    // Until the oldest failure is 15 minutes old: the ten took a few seconds at most.
    assert!((840..=900).contains(&retry_after), "{retry_after}");
    assert_eq!(
        limited.json::<Value>().await.expect("JSON"),
        json!({
            "type": "/problems/auth.too_many_sign_ins",
            "title": "Too Many Requests",
            "status": 429,
            "detail": "too many failed sign-ins for this email: try again later",
        })
    );
}

#[tokio::test]
async fn at_most_ten_of_many_sign_ins_sent_at_once_reach_the_password_check() {
    let dir = data_dir();
    let url = serve(dir.path()).await;
    let attempts = (0..50).map(|_| login(&url, "ana@example.com", "wrong horse"));
    let statuses: Vec<StatusCode> = futures::future::join_all(attempts)
        .await
        .iter()
        .map(reqwest::Response::status)
        .collect();
    let checked = statuses
        .iter()
        .filter(|status| **status == StatusCode::UNAUTHORIZED)
        .count();
    let refused = statuses
        .iter()
        .filter(|status| **status == StatusCode::TOO_MANY_REQUESTS)
        .count();

    assert_eq!((checked, refused), (10, 40), "{statuses:?}");
}

#[tokio::test]
async fn an_email_longer_than_any_user_s_is_refused_before_it_is_counted() {
    let dir = data_dir();
    let url = serve(dir.path()).await;
    let long = format!("{}@example.com", "a".repeat(250));

    for _ in 0..20 {
        assert_eq!(
            login(&url, &long, "correct horse").await.status(),
            StatusCode::UNAUTHORIZED
        );
    }
}

#[tokio::test]
async fn a_body_past_16_kib_is_refused_on_the_routes_of_signing_in() {
    let dir = data_dir();
    let url = serve(dir.path()).await;
    let password = "a".repeat(32 * 1024);

    let refused = login(&url, "ana@example.com", &password).await;

    assert_eq!(refused.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn nobody_signs_in_while_a_user_of_hangar_yml_is_wrong_and_no_list_was_read_whole() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let hash = PasswordHash::new("correct horse").expect("hashed");

    write_config(
        dir.path(),
        &format!(
            "categories: []\nusers:\n  - {{ name: Ana, email: ana@example.com, passwordHash: '{hash}' }}\n  - {{ name: Bo, email: bo }}\n"
        ),
    );

    let url = serve(dir.path()).await;

    assert_eq!(
        login(&url, "ana@example.com", "correct horse")
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
}

/// Writes `STEP=<step>` to `.env.global` by hand, then waits until the server reads it, each read signed in with
/// `cookie` and answered 200: the watcher's reload reads every file of the store, so a `hangar.yml` written before it
/// has been read too. Panics past 5 s.
async fn reloaded(root: &Path, url: &str, cookie: &str, step: &str) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);

    std::fs::write(root.join(".env.global"), format!("STEP={step}\n")).expect("written");

    loop {
        let read = reqwest::Client::new()
            .get(format!("{url}/api/env"))
            .header(COOKIE, cookie)
            .send()
            .await
            .expect("the server answers");

        assert_eq!(read.status(), StatusCode::OK, "the session stands: {step}");

        if read.json::<Value>().await.expect("JSON")["variables"]["STEP"] == step {
            return;
        }

        assert!(
            std::time::Instant::now() < deadline,
            "{step} read within 5 s"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_session_ends_once_a_pull_writes_hangar_yml_whole_again_without_the_user() {
    let dir = data_dir();

    // Kept from the start, so that a read of it is the watcher's.
    std::fs::write(dir.path().join(".env.global"), "STEP=start\n").expect("written");

    let url = serve(dir.path()).await;
    let cookie = session_of(&login(&url, "ana@example.com", "correct horse").await);
    let file = DataDir::new(dir.path())
        .expect("a data directory")
        .config_file()
        .to_owned();

    // As a pull leaves it, not there, empty, then with a mistake: the last whole list stands through each, once read.
    std::fs::remove_file(&file).expect("removed");
    reloaded(dir.path(), &url, &cookie, "not there").await;
    assert_eq!(
        session(&url, &cookie).await.status(),
        StatusCode::OK,
        "not there"
    );

    std::fs::write(&file, "").expect("written");
    reloaded(dir.path(), &url, &cookie, "empty").await;
    assert_eq!(
        session(&url, &cookie).await.status(),
        StatusCode::OK,
        "empty"
    );

    write_config(
        dir.path(),
        "categories: []\nusers:\n  - { name: Bo, email: bo }\n",
    );
    reloaded(dir.path(), &url, &cookie, "a mistake").await;
    assert_eq!(
        session(&url, &cookie).await.status(),
        StatusCode::OK,
        "a mistake"
    );

    // Whole again, without Ana.
    write_config(
        dir.path(),
        "categories: []\nusers:\n  - { name: Bo, email: bo@example.com }\n",
    );
    assert_eq!(
        refused(|| session(&url, &cookie)).await.status(),
        StatusCode::UNAUTHORIZED,
        "fixed, without Ana"
    );
}

#[tokio::test]
async fn a_user_with_no_password_hash_signs_in_with_the_one_of_their_variable() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let hash = PasswordHash::new("correct horse").expect("hashed");

    write_config(
        dir.path(),
        "categories: []\nusers:\n  - { name: Zoé Martin, email: zoe@example.com }\n",
    );

    let url = serve_with_hashes(
        dir.path(),
        &[("ZO__MARTIN_PASSWORD_HASH", &hash.to_string())],
    )
    .await;
    let signed_in = login(&url, "zoe@example.com", "correct horse").await;

    assert_eq!(signed_in.status(), StatusCode::OK);
    assert_eq!(
        signed_in.json::<Value>().await.expect("JSON"),
        json!({ "name": "Zoé Martin", "email": "zoe@example.com" })
    );
}

#[tokio::test]
async fn the_password_hash_of_hangar_yml_wins_over_the_environment_s() {
    let dir = data_dir();
    let ana = PasswordHash::new("another horse").expect("hashed");
    let bo = PasswordHash::new("bo's own horse").expect("hashed");
    let url = serve_with_hashes(
        dir.path(),
        &[
            ("ANA_PASSWORD_HASH", &ana.to_string()),
            ("BO_PASSWORD_HASH", &bo.to_string()),
        ],
    )
    .await;

    assert_eq!(
        login(&url, "bo@example.com", "bo's own horse")
            .await
            .status(),
        StatusCode::OK,
        "Bo has no passwordHash: the environment's signs Bo in"
    );
    assert_eq!(
        login(&url, "ana@example.com", "another horse")
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        login(&url, "ana@example.com", "correct horse")
            .await
            .status(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn a_user_with_neither_hash_is_refused_as_one_with_no_password() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let hash = PasswordHash::new("correct horse").expect("hashed");

    write_config(
        dir.path(),
        "categories: []\nusers:\n  - { name: Bo, email: bo@example.com }\n  - { name: Cy, email: cy@example.com }\n",
    );

    let url = serve_with_hashes(dir.path(), &[("CY_PASSWORD_HASH", &hash.to_string())]).await;

    assert_eq!(
        login(&url, "cy@example.com", "correct horse")
            .await
            .status(),
        StatusCode::OK
    );

    let refused = login(&url, "bo@example.com", "correct horse").await;

    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        refused.json::<Value>().await.expect("JSON")["type"],
        "/problems/auth.invalid_credentials"
    );
}

#[tokio::test]
async fn nobody_signs_in_while_a_hash_of_the_environment_that_a_user_takes_is_wrong() {
    let dir = data_dir();
    // As compose reads `$argon2id$v=19$…` written unquoted in a `.env`.
    let url = serve_with_hashes(dir.path(), &[("BO_PASSWORD_HASH", "=19=19456,t=2,p=1")]).await;

    assert_eq!(
        login(&url, "ana@example.com", "correct horse")
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn nobody_signs_in_while_two_users_take_the_same_variable_that_the_environment_sets() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let hash = PasswordHash::new("correct horse").expect("hashed");

    write_config(
        dir.path(),
        &format!(
            "categories: []\nusers:\n  - {{ name: Ana Maria, email: ana@example.com }}\n  - {{ name: Ana-Maria, email: anamaria@example.com }}\n  - {{ name: Bo, email: bo@example.com, passwordHash: '{hash}' }}\n"
        ),
    );

    let unset = serve_with_hashes(dir.path(), &[]).await;

    assert_eq!(
        login(&unset, "bo@example.com", "correct horse")
            .await
            .status(),
        StatusCode::OK,
        "the file alone is valid"
    );

    let set = serve_with_hashes(
        dir.path(),
        &[("ANA_MARIA_PASSWORD_HASH", &hash.to_string())],
    )
    .await;

    for email in ["ana@example.com", "bo@example.com"] {
        assert_eq!(
            login(&set, email, "correct horse").await.status(),
            StatusCode::UNAUTHORIZED,
            "{email}"
        );
    }
}

#[tokio::test]
async fn a_password_hash_written_over_the_environment_s_ends_the_sessions_opened_before() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let from_environment = PasswordHash::new("correct horse").expect("hashed");

    write_config(
        dir.path(),
        "categories: []\nusers:\n  - { name: Ana, email: ana@example.com }\n",
    );

    let url = serve_with_hashes(
        dir.path(),
        &[("ANA_PASSWORD_HASH", &from_environment.to_string())],
    )
    .await;
    let cookie = session_of(&login(&url, "ana@example.com", "correct horse").await);
    let from_file = PasswordHash::new("another horse").expect("hashed");

    save_config(
        &url,
        &cookie,
        &format!(
            "categories: []\nusers:\n  - {{ name: Ana, email: ana@example.com, passwordHash: '{from_file}' }}\n"
        ),
    )
    .await;

    let refused = session(&url, &cookie).await;

    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        refused.json::<Value>().await.expect("JSON")["type"],
        "/problems/auth.credentials_changed"
    );
}

#[tokio::test]
async fn a_route_that_takes_a_session_answers_401_in_the_api_s_shape_without_one() {
    let dir = data_dir();
    let url = serve(dir.path()).await;

    let response = reqwest::get(format!("{url}/api/auth/session"))
        .await
        .expect("the server answers");

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(response.headers()[CONTENT_TYPE], "application/problem+json");
    assert!(response.headers().contains_key(WWW_AUTHENTICATE));
}

#[tokio::test]
async fn a_tampered_cookie_or_one_of_another_secret_is_refused() {
    let dir = data_dir();
    let url = serve(dir.path()).await;
    let cookie = session_of(&login(&url, "ana@example.com", "correct horse").await);
    let tampered = cookie.replacen("hangar-session=", "hangar-session=A", 1);
    let other_secret = forged(&cookie, "another secret, of at least 32 bytes", |_| {});

    for cookie in [tampered, other_secret] {
        let refused = session(&url, &cookie).await;

        assert_eq!(refused.status(), StatusCode::UNAUTHORIZED, "{cookie}");
        assert_eq!(
            refused.json::<Value>().await.expect("JSON")["detail"],
            "the session is not valid or has expired: sign in again"
        );
    }
}

#[tokio::test]
async fn an_expired_session_is_refused_and_one_a_day_old_renewed() {
    let dir = data_dir();
    let url = serve(dir.path()).await;
    let cookie = session_of(&login(&url, "ana@example.com", "correct horse").await);
    let expired = forged(&cookie, SECRET, |held| held["expires"] = json!(epoch(-1)));
    let a_day_old = forged(&cookie, SECRET, |held| {
        held["issued"] = json!(epoch(-25 * HOUR));
        held["expires"] = json!(epoch(7 * DAY - 25 * HOUR));
    });

    assert_eq!(
        session(&url, &expired).await.status(),
        StatusCode::UNAUTHORIZED
    );

    let renewed = session(&url, &a_day_old).await;

    assert_eq!(renewed.status(), StatusCode::OK);
    assert!(
        renewed.headers()[SET_COOKIE]
            .to_str()
            .expect("text")
            .contains("Max-Age=604800")
    );
}

#[tokio::test]
async fn a_session_ends_thirty_days_after_the_sign_in_whatever_its_renewals() {
    let dir = data_dir();
    let url = serve(dir.path()).await;
    let cookie = session_of(&login(&url, "ana@example.com", "correct horse").await);
    let renewed_for_a_month = forged(&cookie, SECRET, |held| {
        held["issued"] = json!(epoch(-30 * DAY));
        held["expires"] = json!(epoch(HOUR));
    });
    let nearly_a_month = forged(&cookie, SECRET, |held| {
        held["issued"] = json!(epoch(-29 * DAY));
        held["expires"] = json!(epoch(HOUR));
    });

    assert_eq!(
        session(&url, &renewed_for_a_month).await.status(),
        StatusCode::UNAUTHORIZED
    );

    let last_renewal = session(&url, &nearly_a_month).await;
    let set_cookie = last_renewal.headers()[SET_COOKIE]
        .to_str()
        .expect("text")
        .to_owned();
    let max_age = Cookie::parse(set_cookie)
        .expect("a cookie")
        .max_age()
        .expect("a Max-Age")
        .whole_seconds();

    assert_eq!(last_renewal.status(), StatusCode::OK);
    assert!(
        (DAY - 60..=DAY).contains(&max_age),
        "renewed up to the thirtieth day alone: {max_age}"
    );
}

#[tokio::test]
async fn a_change_of_password_ends_the_sessions_opened_before() {
    let dir = data_dir();
    let url = serve(dir.path()).await;
    let cookie = session_of(&login(&url, "ana@example.com", "correct horse").await);
    let hash = PasswordHash::new("another horse").expect("hashed");

    save_config(
        &url,
        &cookie,
        &format!(
            "categories: []\nusers:\n  - {{ name: Ana, email: ana@example.com, passwordHash: '{hash}' }}\n"
        ),
    )
    .await;

    let refused = session(&url, &cookie).await;

    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        refused.json::<Value>().await.expect("JSON")["detail"],
        "the user's credentials have changed: sign in again"
    );
    assert_eq!(
        login(&url, "ana@example.com", "another horse")
            .await
            .status(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn a_user_removed_from_hangar_yml_is_signed_out() {
    let dir = data_dir();
    let url = serve(dir.path()).await;
    let cookie = session_of(&login(&url, "ana@example.com", "correct horse").await);

    save_config(
        &url,
        &cookie,
        "categories: []\nusers:\n  - { name: Bo, email: bo@example.com }\n",
    )
    .await;

    let refused = session(&url, &cookie).await;

    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        refused.json::<Value>().await.expect("JSON")["detail"],
        "the session's user is no longer in hangar.yml"
    );
}

#[tokio::test]
async fn a_user_s_token_reaches_a_route_that_takes_a_session() {
    let dir = data_dir();
    let url = serve(dir.path()).await;

    let response = with_token(&url, "/api/config", TOKEN).await;

    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response.json::<Value>().await.expect("JSON")["source"]
            .as_str()
            .is_some_and(|source| source.contains("ana@example.com"))
    );
}

#[tokio::test]
async fn a_token_that_is_no_user_s_is_a_401() {
    let dir = data_dir();
    let url = serve(dir.path()).await;

    let refused = with_token(&url, "/api/config", "hgr_another-token").await;

    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    assert!(refused.headers().contains_key(WWW_AUTHENTICATE));

    let problem = refused.json::<Value>().await.expect("JSON");

    assert_eq!(problem["type"], "/problems/auth.unknown_token");
    assert_eq!(
        problem["detail"],
        "the token is not the token of any user in hangar.yml"
    );
}

#[tokio::test]
async fn the_token_of_a_user_removed_from_hangar_yml_by_hand_is_refused_once_the_watcher_sees_it() {
    let dir = data_dir();
    let url = serve(dir.path()).await;

    assert_eq!(
        with_token(&url, "/api/config", TOKEN).await.status(),
        StatusCode::OK
    );

    // By hand: the server reads the users again at the watcher's event, within moments.
    write_config(
        dir.path(),
        "categories: []\nusers:\n  - { name: Bo, email: bo@example.com }\n",
    );

    let refused = refused(|| with_token(&url, "/api/config", TOKEN)).await;

    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        refused.json::<Value>().await.expect("JSON")["type"],
        "/problems/auth.unknown_token"
    );
}

#[tokio::test]
async fn a_token_does_not_open_the_session_route() {
    let dir = data_dir();
    let url = serve(dir.path()).await;

    let refused = with_token(&url, "/api/auth/session", TOKEN).await;

    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        refused.json::<Value>().await.expect("JSON")["detail"],
        "the request carries no credential, which this route takes"
    );
}

/// Bo's token, whose hash Hangar's environment gives, as `BO_TOKEN_HASH` or in the file of `BO_TOKEN_HASH_FILE`.
const BO_TOKEN: &str = "hgr_bo-token";

#[tokio::test]
async fn a_token_whose_hash_the_environment_gives_reaches_a_route_that_takes_a_session() {
    let dir = data_dir();
    let secrets = tempfile::tempdir().expect("a temporary directory");
    let hash = TokenHash::of(BO_TOKEN).to_string();
    let file = secrets.path().join("bo_token_hash");

    std::fs::write(&file, format!("{hash}\n")).expect("written");

    let file = file.display().to_string();

    for variable in [("BO_TOKEN_HASH", &hash), ("BO_TOKEN_HASH_FILE", &file)] {
        let url = serve_with_hashes(dir.path(), &[(variable.0, variable.1.as_str())]).await;

        assert_eq!(
            with_token(&url, "/api/config", BO_TOKEN).await.status(),
            StatusCode::OK,
            "{}",
            variable.0
        );
        assert_eq!(
            with_token(&url, "/api/config", TOKEN).await.status(),
            StatusCode::OK,
            "Ana's own, from hangar.yml, too"
        );
    }
}

#[tokio::test]
async fn the_token_hash_of_hangar_yml_wins_over_the_environment_s() {
    let dir = data_dir();
    let url = serve_with_hashes(
        dir.path(),
        &[("ANA_TOKEN_HASH", &TokenHash::of(BO_TOKEN).to_string())],
    )
    .await;

    assert_eq!(
        with_token(&url, "/api/config", TOKEN).await.status(),
        StatusCode::OK
    );
    assert_eq!(
        with_token(&url, "/api/config", BO_TOKEN).await.status(),
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn nobody_signs_in_while_a_token_hash_of_the_environment_that_a_user_takes_is_wrong() {
    let dir = data_dir();
    let secrets = tempfile::tempdir().expect("a temporary directory");
    let hash = TokenHash::of(BO_TOKEN).to_string();
    let file = secrets.path().join("bo_token_hash");

    std::fs::write(&file, &hash).expect("written");

    let file = file.display().to_string();
    let missing = secrets.path().join("missing").display().to_string();
    let ana_s = TokenHash::of(TOKEN).to_string();
    let cases: [&[(&str, &str)]; 4] = [
        &[("BO_TOKEN_HASH", &hash), ("BO_TOKEN_HASH_FILE", &file)],
        &[("BO_TOKEN_HASH", "3f2a")],
        &[("BO_TOKEN_HASH_FILE", &missing)],
        // Ana's, which hangar.yml gives her.
        &[("BO_TOKEN_HASH", &ana_s)],
    ];

    for hashes in cases {
        let url = serve_with_hashes(dir.path(), hashes).await;

        assert_eq!(
            with_token(&url, "/api/config", TOKEN).await.status(),
            StatusCode::UNAUTHORIZED,
            "{hashes:?}"
        );
        assert_eq!(
            login(&url, "ana@example.com", "correct horse")
                .await
                .status(),
            StatusCode::UNAUTHORIZED,
            "{hashes:?}"
        );
    }
}

#[tokio::test]
async fn signing_out_clears_the_cookie() {
    let dir = data_dir();
    let url = serve(dir.path()).await;

    let response = reqwest::Client::new()
        .post(format!("{url}/api/auth/logout"))
        .header(ORIGIN, URL)
        .send()
        .await
        .expect("the server answers");
    let set_cookie = response.headers()[SET_COOKIE].to_str().expect("text");

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(
        set_cookie.starts_with(&format!("{SESSION}=;")),
        "{set_cookie}"
    );
    assert!(set_cookie.contains("Max-Age=0"), "{set_cookie}");
}

#[tokio::test]
async fn a_post_from_another_origin_is_refused_before_it_signs_in() {
    let dir = data_dir();
    let url = serve(dir.path()).await;

    let refused = reqwest::Client::new()
        .post(format!("{url}/api/auth/login"))
        .header(ORIGIN, "https://evil.example.com")
        .json(&json!({ "email": "ana@example.com", "password": "correct horse" }))
        .send()
        .await
        .expect("the server answers");

    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    assert!(refused.headers().get(SET_COOKIE).is_none());
    assert_eq!(
        refused.json::<Value>().await.expect("JSON"),
        json!({
            "type": "/problems/auth.cross_origin",
            "title": "Forbidden",
            "status": 403,
            "detail": "the request comes from another origin than https://hangar.example.com",
            "origin": "https://hangar.example.com",
        })
    );
}

#[tokio::test]
async fn the_options_say_no_provider_is_configured_and_its_routes_are_404() {
    let dir = data_dir();
    let url = serve(dir.path()).await;

    let options = reqwest::get(format!("{url}/api/auth/options"))
        .await
        .expect("the server answers");
    let oidc = reqwest::get(format!("{url}/api/auth/oidc/login"))
        .await
        .expect("the server answers");

    assert_eq!(
        options.json::<Value>().await.expect("JSON"),
        json!({ "oidc": false })
    );
    assert_eq!(oidc.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn over_plain_http_the_session_is_neither_secure_nor_prefixed() {
    let dir = data_dir();
    let url = serve_at(dir.path(), "http://hangar.lan:3010").await;
    let over_https = serve(dir.path()).await;

    let signed_in = reqwest::Client::new()
        .post(format!("{url}/api/auth/login"))
        .header(ORIGIN, "http://hangar.lan:3010")
        .json(&json!({ "email": "ana@example.com", "password": "correct horse" }))
        .send()
        .await
        .expect("the server answers");
    let set_cookie = signed_in.headers()[SET_COOKIE]
        .to_str()
        .expect("text")
        .to_owned();
    let cookie = Cookie::parse(set_cookie.clone()).expect("a cookie");
    let plain = format!("{}={}", cookie.name(), cookie.value());

    assert_eq!(cookie.name(), "hangar-session");
    assert!(!set_cookie.contains("Secure"), "{set_cookie}");
    assert!(
        set_cookie.contains("HttpOnly") && set_cookie.contains("SameSite=Lax"),
        "{set_cookie}"
    );
    assert_eq!(session(&url, &plain).await.status(), StatusCode::OK);

    let prefixed = session_of(&login(&over_https, "ana@example.com", "correct horse").await);

    assert_eq!(
        session(&url, &prefixed).await.status(),
        StatusCode::UNAUTHORIZED,
        "a cookie of the other scheme is no session"
    );
    assert_eq!(
        session(&over_https, &plain).await.status(),
        StatusCode::UNAUTHORIZED
    );
}

/// A client of no daemon: these tests call no Docker route.
fn docker() -> hangar_core::Docker {
    hangar_core::Docker::with_host("tcp://127.0.0.1:9").expect("a client")
}

/// A git repository at `dir`, its one commit a store whose `hangar.yml` lists `users`, the lines of its `users:`.
fn store_repository(dir: &Path, users: &str) {
    std::fs::create_dir_all(dir.join("config")).expect("created");
    std::fs::write(
        dir.join("config/hangar.yml"),
        format!("categories: []\nusers:\n{users}"),
    )
    .expect("written");

    for args in [
        &["init", "--quiet", "--initial-branch=main"][..],
        &["add", "."],
        &["commit", "--quiet", "--message", "the store"],
    ] {
        git(dir, args);
    }
}

/// Runs git in `dir`, as a user of its own, as the CLI or an operator would, outside the server.
fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(args)
        .current_dir(dir)
        .status()
        .expect("git runs");

    assert!(status.success(), "git {args:?}");
}

/// Signs in with `email` and `password` until it succeeds: every 500 ms for 5 s at most, within the ten attempts an
/// email has.
async fn signs_in_within_5_s(url: &str, email: &str, password: &str) {
    for _ in 0..10 {
        if login(url, email, password).await.status() == StatusCode::OK {
            return;
        }

        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    panic!("{email} cannot sign in within 5 s");
}

#[tokio::test]
async fn signs_in_the_users_of_a_store_cloned_outside_the_server_then_cloned_again() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let data = dir.path().join("data");
    let user = |name: &str, password: &str| {
        let hash = PasswordHash::new(password).expect("hashed");

        format!("  - {{ name: {name}, email: {name}@example.com, passwordHash: '{hash}' }}\n")
    };

    std::fs::create_dir_all(&data).expect("created");
    store_repository(&dir.path().join("first"), &user("ana", "correct horse"));
    store_repository(&dir.path().join("second"), &user("bo", "another horse"));

    let url = serve(&data).await;

    assert_eq!(
        login(&url, "ana@example.com", "correct horse")
            .await
            .status(),
        StatusCode::UNAUTHORIZED,
        "no store yet"
    );

    // Cloned as the CLI's `hangar store install` does at the first setup, the server telling nothing.
    git(dir.path(), &["clone", "--quiet", "first", "data/app-store"]);
    signs_in_within_5_s(&url, "ana@example.com", "correct horse").await;

    // Removed and cloned again: the new `app-store/` is watched in its turn.
    std::fs::remove_dir_all(data.join("app-store")).expect("removed");
    git(
        dir.path(),
        &["clone", "--quiet", "second", "data/app-store"],
    );
    signs_in_within_5_s(&url, "bo@example.com", "another horse").await;

    let file = data.join("app-store/config/hangar.yml");
    let source = std::fs::read_to_string(&file).expect("read");

    std::fs::write(&file, format!("{source}{}", user("cy", "third horse"))).expect("written");
    signs_in_within_5_s(&url, "cy@example.com", "third horse").await;
}
