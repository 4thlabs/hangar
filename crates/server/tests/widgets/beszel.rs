//! Beszel's route, `beszel-server-stats`'s service, on a fake Beszel hub.

use std::collections::HashMap;

use axum::Json;
use axum::extract::Query;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use hangar_api::Services as _;
use hangar_api::{BeszelData, BeszelRead, BeszelSystem, Float};
use http::StatusCode;
use serde_json::json;

use super::{Calls, Fixture, Server, counted};

/// A hub on port 0, which lists a system up and one that never reported to its token alone; its URL.
async fn beszel() -> String {
    beszel_counted(&Calls::default()).await
}

/// The hub of [`beszel`], which counts every call it answers in `calls`; its URL.
async fn beszel_counted(calls: &Calls) -> String {
    let router = axum::Router::new().route("/api/collections/systems/records", get(systems));

    quoll::test::spawn(counted(router, calls)).await
}

/// The server of a store that places a card of the hub at `url`, with `token` as its key.
async fn serve(url: &str, token: &str) -> (Fixture, Server) {
    let fixture = Fixture::new(&format!(
        "  - {{ type: beszel-server-stats, column: 2, url: '{url}' }}\n"
    ));

    fixture.env(&format!("BESZEL_API_KEY={token}\n"));

    let server = fixture.serve().await;

    (fixture, server)
}

async fn systems(headers: HeaderMap, Query(query): Query<HashMap<String, String>>) -> Response {
    if headers
        .get("authorization")
        .is_none_or(|key| key != "beszel-token")
    {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    // PocketBase pages its lists by 30 unless asked otherwise.
    assert_eq!(
        (
            query["sort"].as_str(),
            query["fields"].as_str(),
            query["perPage"].as_str()
        ),
        ("name", "id,name,status,info", "100")
    );

    Json(json!({
        "page": 1,
        "perPage": 100,
        "totalItems": 2,
        "items": [
            {
                "id": "a1",
                "name": "nas",
                "status": "up",
                "info": { "u": 86_400.0, "cpu": 12.5, "mp": 40.0, "dp": 70.0, "dt": 51.0, "m": "Intel N100", "c": 4 },
            },
            { "id": "b2", "name": "pi", "status": "pending", "info": {} },
        ],
    }))
    .into_response()
}

#[tokio::test]
async fn reads_each_system_as_its_agent_last_reported_it() -> quoll::Result<()> {
    let url = beszel().await;
    let fixture = Fixture::new(&format!(
        "  - {{ type: beszel-server-stats, column: 2, url: '{url}' }}\n"
    ));

    fixture.env("BESZEL_API_KEY=beszel-token\n");

    let server = fixture.serve().await;
    let key = server.key("beszel-server-stats").await;

    let data = server
        .api()
        .services()
        .beszel(&key, BeszelRead { systems: true })
        .await?
        .value;

    assert_eq!(
        data,
        BeszelData {
            systems: Some(vec![
                BeszelSystem {
                    id: "a1".to_owned(),
                    name: "nas".to_owned(),
                    status: "up".to_owned(),
                    up: true,
                    uptime: Some(86_400),
                    cpu: Float(12.5),
                    memory: Float(40.0),
                    disk: Float(70.0),
                    temperature: Some(Float(51.0)),
                    cpu_model: Some("Intel N100".to_owned()),
                },
                BeszelSystem {
                    id: "b2".to_owned(),
                    name: "pi".to_owned(),
                    status: "pending".to_owned(),
                    up: false,
                    uptime: None,
                    cpu: Float(0.0),
                    memory: Float(0.0),
                    disk: Float(0.0),
                    temperature: None,
                    cpu_model: None,
                },
            ]),
        }
    );
    assert_eq!(
        server
            .api()
            .services()
            .beszel(&key, BeszelRead { systems: false })
            .await?
            .value,
        BeszelData { systems: None },
        "a part not asked is not read"
    );
    Ok(())
}

#[tokio::test]
async fn reads_a_card_in_one_load_of_one_call_kept_for_its_ttl() -> quoll::Result<()> {
    let calls = Calls::default();
    let url = beszel_counted(&calls).await;
    let (_fixture, server) = serve(&url, "beszel-token").await;
    let key = server.key("beszel-server-stats").await;

    for _ in 0..2 {
        server
            .api()
            .services()
            .beszel(&key, BeszelRead { systems: true })
            .await?;
    }

    assert_eq!(calls.get(), 1, "the systems, once within the ttl");
    Ok(())
}

#[tokio::test]
async fn fails_a_card_whose_hub_refuses_its_token() {
    let url = beszel().await;
    let (_fixture, server) = serve(&url, "another-token").await;
    let key = server.key("beszel-server-stats").await;

    assert_eq!(
        server
            .problem(&format!("/api/services/beszel/{key}?systems=true"))
            .await,
        (
            StatusCode::BAD_GATEWAY,
            Some("widgets.unavailable".to_owned())
        )
    );
}

#[tokio::test]
async fn places_its_card_no_more_once_hangar_yml_edited_by_hand_says_so() -> quoll::Result<()> {
    let url = beszel().await;
    let (fixture, server) = serve(&url, "beszel-token").await;
    let key = server.key("beszel-server-stats").await;
    let read = BeszelRead { systems: true };

    server.api().services().beszel(&key, read).await?;

    // Edited by hand to place no Beszel: the watcher sees it.
    super::edit_by_hand(&fixture, "type: beszel-server-stats", "type: clock");

    super::seen("the card placed no more", || async {
        server
            .problem(&format!("/api/services/beszel/{key}?systems=true"))
            .await
            == (
                StatusCode::NOT_FOUND,
                Some("widgets.unknown_placement".to_owned()),
            )
    })
    .await;
    Ok(())
}

#[tokio::test]
async fn follows_the_card_its_route_reads() {
    let calls = Calls::default();
    let (_fixture, server) = serve(&beszel_counted(&calls).await, "beszel-token").await;
    let key = server.key("beszel-server-stats").await;

    server
        .follows_the_card_its_route_reads(
            "beszel",
            &key,
            "systems=true",
            json!({ "systems": true }),
            || calls.get(),
        )
        .await;
}
