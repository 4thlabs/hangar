//! gluetun's route, `gluetun-vpn-status`'s service, on a fake gluetun.

use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use std::time::Duration;

use hangar_api::Changes as _;
use hangar_api::Services as _;
use hangar_api::{Follow, GluetunData, GluetunPublicIp, GluetunRead};
use http::StatusCode;
use serde_json::{Value, json};

use super::{Calls, Fixture, advance, card_change, card_changes, counted};

/// A gluetun on port 0 whose control server answers `public_ip` to its key alone; its URL.
async fn gluetun(public_ip: Value) -> String {
    gluetun_counted(public_ip, &Calls::default()).await
}

/// The gluetun of [`gluetun`], which counts every call it answers in `calls`; its URL.
async fn gluetun_counted(public_ip: Value, calls: &Calls) -> String {
    let router = axum::Router::new()
        .route("/v1/publicip/ip", get(answer))
        .with_state(public_ip);

    quoll::test::spawn(counted(router, calls)).await
}

async fn answer(State(public_ip): State<Value>, headers: HeaderMap) -> Response {
    if headers
        .get("x-api-key")
        .is_none_or(|key| key != "gluetun-key")
    {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    Json(public_ip).into_response()
}

/// What a read of `read` gives of a gluetun that answers `public_ip`.
async fn read(public_ip: Value, read: GluetunRead) -> quoll::Result<GluetunData> {
    let url = gluetun(public_ip).await;
    let fixture = Fixture::new(&format!(
        "  - {{ type: gluetun-vpn-status, column: 1, url: '{url}' }}\n"
    ));

    fixture.env("GLUETUN_API_KEY=gluetun-key\n");

    let server = fixture.serve().await;
    let key = server.key("gluetun-vpn-status").await;

    server
        .api()
        .services()
        .gluetun(&key, read)
        .await
        .map(|card| card.value)
}

/// Where the tunnel of a gluetun that answers `public_ip` exits.
async fn status(public_ip: Value) -> quoll::Result<GluetunPublicIp> {
    let data = read(public_ip, GluetunRead { public_ip: true }).await?;

    Ok(data.public_ip.expect("the address asked"))
}

#[tokio::test]
async fn reads_no_address_unless_asked() -> quoll::Result<()> {
    let data = read(json!(null), GluetunRead { public_ip: false }).await?;

    assert_eq!(data, GluetunData { public_ip: None });
    Ok(())
}

#[tokio::test]
async fn reads_where_the_tunnel_exits() -> quoll::Result<()> {
    let data = status(json!({
        "public_ip": "203.0.113.7",
        "city": "Amsterdam",
        "country": "Netherlands",
        "organization": "Example VPN",
    }))
    .await?;

    assert_eq!(
        data,
        GluetunPublicIp {
            public_ip: "203.0.113.7".to_owned(),
            city: "Amsterdam".to_owned(),
            country: "Netherlands".to_owned(),
        }
    );
    Ok(())
}

#[tokio::test]
async fn reads_a_field_left_out_or_of_another_kind_as_empty() -> quoll::Result<()> {
    let empty = GluetunPublicIp {
        public_ip: String::new(),
        city: String::new(),
        country: String::new(),
    };

    assert_eq!(status(json!(null)).await?, empty);
    assert_eq!(
        status(json!({ "public_ip": 42, "city": null })).await?,
        empty
    );
    Ok(())
}

#[tokio::test]
async fn tries_a_call_again_once_after_a_503() -> quoll::Result<()> {
    let calls = Calls::default();
    let router = axum::Router::new()
        .route(
            "/v1/publicip/ip",
            get(|State(calls): State<Calls>| async move {
                calls.count();

                if calls.get() == 1 {
                    return StatusCode::SERVICE_UNAVAILABLE.into_response();
                }

                Json(json!({ "public_ip": "203.0.113.7" })).into_response()
            }),
        )
        .with_state(calls.clone());
    let url = quoll::test::spawn(router).await;
    let fixture = Fixture::new(&format!(
        "  - {{ type: gluetun-vpn-status, column: 1, url: '{url}' }}\n"
    ));
    let server = fixture.serve().await;
    let key = server.key("gluetun-vpn-status").await;

    let data = server
        .api()
        .services()
        .gluetun(&key, GluetunRead { public_ip: true })
        .await?
        .value;

    assert_eq!(
        data.public_ip.map(|status| status.public_ip).as_deref(),
        Some("203.0.113.7")
    );
    assert_eq!(calls.get(), 2, "the 503, then the call tried again");
    Ok(())
}

#[tokio::test]
async fn fails_after_a_second_503() {
    let calls = Calls::default();
    let router = axum::Router::new()
        .route(
            "/v1/publicip/ip",
            get(|State(calls): State<Calls>| async move {
                calls.count();

                StatusCode::SERVICE_UNAVAILABLE
            }),
        )
        .with_state(calls.clone());
    let url = quoll::test::spawn(router).await;
    let fixture = Fixture::new(&format!(
        "  - {{ type: gluetun-vpn-status, column: 1, url: '{url}' }}\n"
    ));
    let server = fixture.serve().await;
    let key = server.key("gluetun-vpn-status").await;

    let error = server
        .api()
        .services()
        .gluetun(&key, GluetunRead { public_ip: true })
        .await
        .expect_err("gluetun failed twice");

    assert_eq!(error.status(), Some(StatusCode::BAD_GATEWAY));
    assert_eq!(calls.get(), 2, "tried again once, no more");
}

#[tokio::test]
async fn reads_a_card_in_one_load_of_one_call_kept_for_its_ttl() -> quoll::Result<()> {
    let calls = Calls::default();
    let url = gluetun_counted(json!({ "public_ip": "203.0.113.7" }), &calls).await;
    let fixture = Fixture::new(&format!(
        "  - {{ type: gluetun-vpn-status, column: 1, url: '{url}' }}\n"
    ));

    fixture.env("GLUETUN_API_KEY=gluetun-key\n");

    let server = fixture.serve().await;
    let key = server.key("gluetun-vpn-status").await;

    for _ in 0..2 {
        server
            .api()
            .services()
            .gluetun(&key, GluetunRead { public_ip: true })
            .await?;
    }

    assert_eq!(calls.get(), 1, "the public address, once within the ttl");
    Ok(())
}

#[tokio::test]
async fn follows_the_card_its_route_reads() {
    let calls = Calls::default();
    let url = gluetun_counted(json!({ "public_ip": "203.0.113.7" }), &calls).await;
    let fixture = Fixture::new(&format!(
        "  - {{ type: gluetun-vpn-status, column: 1, url: '{url}' }}\n"
    ));

    fixture.env("GLUETUN_API_KEY=gluetun-key\n");

    let server = fixture.serve().await;
    let key = server.key("gluetun-vpn-status").await;

    server
        .follows_the_card_its_route_reads(
            "gluetun",
            &key,
            "publicIp=true",
            json!({ "publicIp": true }),
            || calls.get(),
        )
        .await;
}

#[tokio::test]
async fn loads_a_card_followed_by_three_streams_once_per_9_10_of_its_ttl_and_never_once_they_end() {
    let calls = Calls::default();
    let url = gluetun_counted(json!({ "public_ip": "203.0.113.7" }), &calls).await;
    let fixture = Fixture::new(&format!(
        "  - {{ type: gluetun-vpn-status, column: 1, ttl: 60, url: '{url}' }}\n"
    ));

    fixture.env("GLUETUN_API_KEY=gluetun-key\n");

    let server = fixture.serve().await;
    let key = server.key("gluetun-vpn-status").await;
    let read = GluetunRead { public_ip: true };
    let request: Follow = serde_json::from_value(json!({
        "cards": [{ "service": "gluetun", "widget": key, "read": { "publicIp": true } }],
    }))
    .expect("a body");

    server
        .api()
        .services()
        .gluetun(&key, read)
        .await
        .expect("read");

    let mut streams = Vec::new();

    for _ in 0..3 {
        let mut changes = server
            .api()
            .changes()
            .follow(&request)
            .await
            .expect("followed");

        assert!(!card_change(&mut changes).await.failing, "the state first");
        streams.push(changes);
    }

    // Reloaded 54 s after each load ends, once for the three: the same card, so no stream is told.
    for loads in 2..=5 {
        advance(Duration::from_secs(54)).await;
        tokio::time::timeout(Duration::from_secs(5), calls.reached(loads))
            .await
            .unwrap_or_else(|_| panic!("reloaded while followed: {} calls", calls.get()));
        // Counted as it is called: its load ends, which the next is counted from.
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    advance(Duration::from_secs(30)).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(calls.get(), 5, "one load per reload, whatever the streams");

    for changes in &mut streams {
        assert!(
            card_changes(changes, Duration::from_millis(50))
                .await
                .is_empty(),
            "the same card"
        );
    }

    drop(streams);
    // The server sees the streams closed.
    tokio::time::sleep(Duration::from_millis(500)).await;

    for _ in 0..24 {
        advance(Duration::from_secs(3600)).await;
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    assert_eq!(
        calls.get(),
        5,
        "nothing called over a day once nothing follows it"
    );
}
