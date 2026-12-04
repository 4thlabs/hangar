//! Miniflux's route, `miniflux-entries`'s service, on a fake Miniflux.

use std::collections::HashMap;

use axum::Json;
use axum::extract::Query;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use hangar_api::Services as _;
use hangar_api::{Limit, MinifluxData, MinifluxEntry, MinifluxRead};
use http::StatusCode;
use serde_json::json;

use super::{Calls, Fixture, Server, counted};

/// A Miniflux on port 0, which answers its token alone: 42 entries unread, of which the newest is listed first; its
/// URL.
async fn miniflux() -> String {
    miniflux_counted(&Calls::default()).await
}

/// The Miniflux of [`miniflux`], which counts every call it answers in `calls`; its URL.
async fn miniflux_counted(calls: &Calls) -> String {
    let router = axum::Router::new().route("/v1/entries", get(entries));

    quoll::test::spawn(counted(router, calls)).await
}

/// The server of a store that places a card of the Miniflux at `url`, with `token` as its key.
async fn serve(url: &str, token: &str) -> (Fixture, Server) {
    let fixture = Fixture::new(&format!(
        "  - {{ type: miniflux-entries, column: 2, url: '{url}' }}\n"
    ));

    fixture.env(&format!("MINIFLUX_API_KEY={token}\n"));

    let server = fixture.serve().await;

    (fixture, server)
}

/// The unread count, and the `entries` newest entries.
fn both(entries: u32) -> MinifluxRead {
    MinifluxRead {
        unread: true,
        entries: Some(Limit::new(entries).expect("within the cap")),
    }
}

async fn entries(headers: HeaderMap, Query(query): Query<HashMap<String, String>>) -> Response {
    if headers
        .get("x-auth-token")
        .is_none_or(|key| key != "miniflux-token")
    {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    let entry = |id: u64, status: &str| {
        json!({
            "id": id,
            "title": format!("Entry {id}"),
            "url": format!("https://blog.example.com/{id}"),
            "published_at": "2026-11-25T08:00:00+01:00",
            "status": status,
            "feed": { "id": 3, "title": "A blog" },
        })
    };
    let answer = match query.get("status").map(String::as_str) {
        Some("unread") => {
            assert_eq!(query["limit"], "1");

            json!({ "total": 42, "entries": [entry(9, "unread")] })
        }
        _ => {
            assert_eq!(
                (
                    query["order"].as_str(),
                    query["direction"].as_str(),
                    query["limit"].as_str()
                ),
                ("published_at", "desc", "8")
            );

            json!({ "total": 100, "entries": [entry(9, "unread"), entry(8, "read")] })
        }
    };

    Json(answer).into_response()
}

#[tokio::test]
async fn reads_the_newest_entries_and_counts_the_unread_ones() -> quoll::Result<()> {
    let url = miniflux().await;
    let fixture = Fixture::new(&format!(
        "  - {{ type: miniflux-entries, column: 2, url: '{url}' }}\n"
    ));

    fixture.env("MINIFLUX_API_KEY=miniflux-token\n");

    let server = fixture.serve().await;
    let key = server.key("miniflux-entries").await;

    let read = |unread, entries: Option<u32>| MinifluxRead {
        unread,
        entries: entries.map(|count| Limit::new(count).expect("within the cap")),
    };
    let data = server
        .api()
        .services()
        .miniflux(&key, read(true, Some(8)))
        .await?
        .value;
    let entry = |id: u64, is_unread: bool| MinifluxEntry {
        id,
        title: format!("Entry {id}"),
        url: format!("https://blog.example.com/{id}"),
        feed_title: "A blog".to_owned(),
        published_at: "2026-11-25T08:00:00+01:00".to_owned(),
        is_unread,
    };

    assert_eq!(
        data,
        MinifluxData {
            unread: Some(42),
            entries: Some(vec![entry(9, true), entry(8, false)]),
        }
    );
    assert_eq!(
        server
            .api()
            .services()
            .miniflux(&key, read(true, None))
            .await?
            .value,
        MinifluxData {
            unread: Some(42),
            entries: None,
        },
        "the entries, not asked, are not read"
    );
    Ok(())
}

#[tokio::test]
async fn refuses_more_entries_than_its_part_gives() {
    let url = miniflux().await;
    let fixture = Fixture::new(&format!(
        "  - {{ type: miniflux-entries, column: 2, url: '{url}' }}\n"
    ));
    let server = fixture.serve().await;
    let key = server.key("miniflux-entries").await;
    let (status, _, _) = server
        .get(&format!("/api/services/miniflux/{key}?entries=101"))
        .await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn reads_a_card_in_one_load_of_its_parts_calls_kept_for_its_ttl() -> quoll::Result<()> {
    let calls = Calls::default();
    let url = miniflux_counted(&calls).await;
    let (_fixture, server) = serve(&url, "miniflux-token").await;
    let key = server.key("miniflux-entries").await;

    for _ in 0..2 {
        server.api().services().miniflux(&key, both(8)).await?;
    }

    assert_eq!(
        calls.get(),
        2,
        "the count and the entries, once within the ttl"
    );

    let unread = MinifluxRead {
        unread: true,
        entries: None,
    };

    server.api().services().miniflux(&key, unread).await?;

    assert_eq!(
        calls.get(),
        3,
        "a read of other parts is a card of its own: the count called again"
    );
    Ok(())
}

#[tokio::test]
async fn fails_a_card_whose_miniflux_refuses_its_token() {
    let url = miniflux().await;
    let (_fixture, server) = serve(&url, "another-token").await;
    let key = server.key("miniflux-entries").await;

    assert_eq!(
        server
            .problem(&format!(
                "/api/services/miniflux/{key}?unread=true&entries=8"
            ))
            .await,
        (
            StatusCode::BAD_GATEWAY,
            Some("widgets.unavailable".to_owned())
        )
    );
}

#[tokio::test]
async fn follows_the_card_its_route_reads() {
    let calls = Calls::default();
    let (_fixture, server) = serve(&miniflux_counted(&calls).await, "miniflux-token").await;
    let key = server.key("miniflux-entries").await;

    // A limit not asked left out of the query, and `null` in the body.
    server
        .follows_the_card_its_route_reads(
            "miniflux",
            &key,
            "unread=true",
            json!({ "unread": true, "entries": null }),
            || calls.get(),
        )
        .await;
}
