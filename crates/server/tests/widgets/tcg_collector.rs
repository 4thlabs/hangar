//! tcg-collector's route, `tcg-collector-cards`'s service, on a fake tcg-collector, and the relay of its images.

use std::collections::HashMap;

use axum::Json;
use axum::extract::Query;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use hangar_api::Services as _;
use hangar_api::{
    Float, TcgCard, TcgCardPrices, TcgCollectorData, TcgCollectorRead, TcgDailyPrices,
    TcgFollowedCard, TcgPrices,
};
use http::StatusCode;
use serde_json::{Value, json};

use super::{Calls, Fixture, counted};

/// A tcg-collector on port 0 that knows the product 7 of the game 21 alone, and has its image, and fails the prices of
/// the product 500; its URL.
async fn tcg_collector() -> String {
    tcg_collector_counted(&Calls::default()).await
}

/// The tcg-collector of [`tcg_collector`], which counts every call it answers in `calls`; its URL.
async fn tcg_collector_counted(calls: &Calls) -> String {
    let router = axum::Router::new()
        .route("/api/card", get(card))
        .route("/api/daily", get(daily))
        .route("/api/image", get(image));

    quoll::test::spawn(counted(router, calls)).await
}

/// The server of a store that places a card of the tcg-collector at `url`, following `cards`, its YAML.
async fn serve(url: &str, cards: &str) -> (Fixture, super::Server) {
    let fixture = Fixture::new(&format!(
        "  - {{ type: tcg-collector-cards, column: 2, url: '{url}', days: 14, cards: {cards} }}\n"
    ));
    let server = fixture.serve().await;

    (fixture, server)
}

fn is_known(query: &HashMap<String, String>) -> bool {
    query["game"] == "21" && query["product"] == "7"
}

async fn card(Query(query): Query<HashMap<String, String>>) -> Json<Value> {
    if !is_known(&query) {
        return Json(json!({ "card": null }));
    }

    Json(json!({
        "card": {
            "product": "7",
            "name": "Luke Skywalker",
            "single": true,
            "expansionId": 1,
            "expansion": "Spark of Rebellion",
            "version": 2,
            "added": "2024-03-08",
            "trend": 12.5,
            "low": 9.9,
            "trendFoil": null,
        },
    }))
}

async fn daily(Query(query): Query<HashMap<String, String>>) -> Response {
    assert_eq!(query["days"], "14");

    if query["product"] == "500" {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }

    if !is_known(&query) {
        return Json(json!({ "days": [] })).into_response();
    }

    Json(json!({
        "days": [
            { "day": "2026-11-24", "low": 9.5, "trend": 12.0, "avg1": null, "avg30": null, "low_foil": null, "trend_foil": null, "avg1_foil": null, "avg30_foil": null },
            { "day": "2026-11-25", "low": 9.9, "trend": null },
        ],
    }))
    .into_response()
}

async fn image(Query(query): Query<HashMap<String, String>>) -> Response {
    assert_eq!(query["size"], "small");

    if is_known(&query) {
        return ([(CONTENT_TYPE, "image/jpeg")], "card bytes").into_response();
    }

    StatusCode::NOT_FOUND.into_response()
}

#[tokio::test]
async fn reads_each_card_in_its_order_with_its_prices_and_one_it_does_not_know() -> quoll::Result<()>
{
    let url = tcg_collector().await;
    let fixture = Fixture::new(&format!(
        "  - {{ type: tcg-collector-cards, column: 2, url: '{url}', days: 14, cards: [{{ game: 21, product: 7 }}, \
         {{ game: 1, product: 99 }}] }}\n"
    ));
    let server = fixture.serve().await;
    let key = server.key("tcg-collector-cards").await;

    let read = |cards, prices| TcgCollectorRead { cards, prices };
    let data = server
        .api()
        .services()
        .tcg_collector(&key, read(true, true))
        .await?
        .value;

    assert_eq!(
        data,
        TcgCollectorData {
            cards: Some(vec![
                TcgFollowedCard {
                    game: 21,
                    product: 7,
                    image_id: "card.21-7".to_owned(),
                    card: Some(TcgCard {
                        name: "Luke Skywalker".to_owned(),
                        expansion: Some("Spark of Rebellion".to_owned()),
                        version: Some(2),
                        trend: Some(Float(12.5)),
                        low: Some(Float(9.9)),
                        trend_foil: None,
                    }),
                },
                TcgFollowedCard {
                    game: 1,
                    product: 99,
                    image_id: "card.1-99".to_owned(),
                    card: None,
                },
            ]),
            prices: Some(TcgPrices {
                days: 14,
                cards: vec![
                    TcgCardPrices {
                        game: 21,
                        product: 7,
                        history: vec![
                            TcgDailyPrices {
                                day: "2026-11-24".to_owned(),
                                trend: Some(Float(12.0)),
                                low: Some(Float(9.5)),
                            },
                            TcgDailyPrices {
                                day: "2026-11-25".to_owned(),
                                trend: None,
                                low: Some(Float(9.9)),
                            },
                        ],
                    },
                    TcgCardPrices {
                        game: 1,
                        product: 99,
                        history: vec![],
                    },
                ],
            }),
        }
    );
    assert_eq!(
        server
            .api()
            .services()
            .tcg_collector(&key, read(false, true))
            .await?
            .value
            .cards,
        None,
        "the cards, not asked, are not read"
    );

    let (status, headers, body) = server
        .get(&format!("/api/services/images/{key}/card.21-7"))
        .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[CONTENT_TYPE], "image/jpeg");
    assert_eq!(body, b"card bytes");

    for id in ["card.1-99", "card.not-an-id", "card.1-2-3"] {
        assert_eq!(
            server
                .problem(&format!("/api/services/images/{key}/{id}"))
                .await
                .0,
            StatusCode::NOT_FOUND,
            "{id}"
        );
    }

    Ok(())
}

#[tokio::test]
async fn relays_a_card_s_image_for_tcg_collector_s_widget_alone() {
    let url = tcg_collector().await;
    // A Frigate at tcg-collector's address: a card asked through it would be found, were the relay to fetch it.
    let fixture = Fixture::new(&format!(
        "  - {{ type: tcg-collector-cards, column: 2, url: '{url}', cards: [{{ game: 21, product: 7 }}] }}\n  - {{ \
         type: frigate-events, column: 3, url: '{url}' }}\n"
    ));
    let server = fixture.serve().await;
    let tcg_collector = server.key("tcg-collector-cards").await;
    let frigate = server.key("frigate-events").await;

    assert_eq!(
        server
            .get(&format!("/api/services/images/{tcg_collector}/card.21-7"))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        server
            .problem(&format!("/api/services/images/{frigate}/card.21-7"))
            .await,
        (
            StatusCode::NOT_FOUND,
            Some("widgets.unknown_image".to_owned())
        )
    );
}

#[tokio::test]
async fn reads_a_card_in_one_load_of_a_call_per_followed_card_and_part() -> quoll::Result<()> {
    let calls = Calls::default();
    let url = tcg_collector_counted(&calls).await;
    let (_fixture, server) =
        serve(&url, "[{ game: 21, product: 7 }, { game: 1, product: 99 }]").await;
    let key = server.key("tcg-collector-cards").await;
    let read = TcgCollectorRead {
        cards: true,
        prices: true,
    };

    for _ in 0..2 {
        server.api().services().tcg_collector(&key, read).await?;
    }

    assert_eq!(
        calls.get(),
        4,
        "an entry and the prices of each card, once within the ttl"
    );
    Ok(())
}

#[tokio::test]
async fn fails_a_card_whose_prices_of_one_followed_card_fail() {
    let url = tcg_collector().await;
    let (_fixture, server) = serve(
        &url,
        "[{ game: 21, product: 7 }, { game: 21, product: 500 }]",
    )
    .await;
    let key = server.key("tcg-collector-cards").await;

    assert_eq!(
        server
            .problem(&format!(
                "/api/services/tcg-collector/{key}?cards=true&prices=true"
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
    let (_fixture, server) = serve(
        &tcg_collector_counted(&calls).await,
        "[{ game: 21, product: 7 }]",
    )
    .await;
    let key = server.key("tcg-collector-cards").await;

    server
        .follows_the_card_its_route_reads(
            "tcg-collector",
            &key,
            "cards=true&prices=true",
            json!({ "cards": true, "prices": true }),
            || calls.get(),
        )
        .await;
}
