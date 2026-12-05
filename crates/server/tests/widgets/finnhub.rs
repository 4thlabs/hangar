//! Finnhub's route, `stock-prices`' service, on a fake Finnhub.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Json;
use axum::extract::{Query, Request};
use axum::http::HeaderMap;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use hangar_api::Changes as _;
use hangar_api::Services as _;
use hangar_api::{
    FinnhubCloses, FinnhubData, FinnhubProfile, FinnhubQuote, FinnhubRead, Float, Follow, Shown,
};
use hangar_server::Settings;
use http::StatusCode;
use serde_json::{Value, json};

use std::time::Duration;

use super::{
    Calls, Down, Fixture, Server, advance, card_change, card_changes, keeps_through_a_failed_reload,
};

/// A Finnhub on port 0 that answers its key alone. It quotes `AAPL`, with its profile and its closes, and `AIR.PA`,
/// with no profile and its closes refused, as on the free plan; it knows no `NOPE`, and its plan quotes no `SAN.MC`, a
/// 403, nor `BLKD`, a 451. It quotes `PRIV`, whose profile and closes it refuses, a 403, and `LGL`, whose profile and
/// closes it withholds, a 451. It quotes `BRKN`, whose profile fails, and `CNDL`, whose closes fail, a 500. Its URL.
async fn finnhub() -> String {
    counting(Calls::default()).await
}

/// The Finnhub of [`finnhub`], which counts every call it answers; its URL.
async fn counting(calls: Calls) -> String {
    counting_down(calls, Down::default()).await
}

/// The Finnhub of [`counting`], which answers 500 to the profile of `AAPL` once `down` is set, so that a card whose
/// quotes still come fails on that part alone; its URL.
/// whose quotes still come fails on its other parts alone; its URL.
async fn counting_down(calls: Calls, down: Down) -> String {
    let router = axum::Router::new()
        .route("/api/v1/quote", get(quote))
        .route("/api/v1/stock/profile2", get(profile))
        .route("/api/v1/stock/candle", get(candles))
        .layer(axum::middleware::from_fn(
            move |request: Request, next: Next| {
                let (calls, down) = (calls.clone(), down.clone());

                async move {
                    calls.count();

                    let profile_of_aapl = request.uri().path() == "/api/v1/stock/profile2"
                        && request.uri().query() == Some("symbol=AAPL");

                    if profile_of_aapl && down.fails() {
                        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
                    }

                    next.run(request).await
                }
            },
        ));

    quoll::test::spawn(router).await
}

/// The Finnhub of [`finnhub`], which answers 429 to a call past `most` in flight at once, as a rate limit of calls a
/// second does, each call taking 20 ms; its URL.
async fn limited(most: usize) -> String {
    let in_flight = Arc::new(AtomicUsize::new(0));
    let router = axum::Router::new()
        .route("/api/v1/quote", get(quote))
        .route("/api/v1/stock/profile2", get(profile))
        .route("/api/v1/stock/candle", get(candles))
        .layer(axum::middleware::from_fn(
            move |request: Request, next: Next| {
                let in_flight = Arc::clone(&in_flight);

                async move {
                    if in_flight.fetch_add(1, Ordering::SeqCst) >= most {
                        in_flight.fetch_sub(1, Ordering::SeqCst);

                        return StatusCode::TOO_MANY_REQUESTS.into_response();
                    }

                    tokio::time::sleep(Duration::from_millis(20)).await;

                    let response = next.run(request).await;

                    in_flight.fetch_sub(1, Ordering::SeqCst);
                    response
                }
            },
        ));

    quoll::test::spawn(router).await
}

fn refused(headers: &HeaderMap) -> bool {
    headers
        .get("x-finnhub-token")
        .is_none_or(|key| key != "finnhub-key")
}

async fn quote(headers: HeaderMap, Query(query): Query<HashMap<String, String>>) -> Response {
    if refused(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    let quote = match query["symbol"].as_str() {
        "AAPL" => {
            json!({ "c": 190.5, "d": 2.0, "dp": 1.06, "h": 191.0, "l": 187.0, "o": 188.0, "pc": 188.5 })
        }
        "AIR.PA" | "BRKN" | "CNDL" | "PRIV" | "LGL" => {
            json!({ "c": 140.0, "dp": -0.5, "h": 141.0, "l": 139.0, "o": 140.5 })
        }
        "SAN.MC" => return withheld(StatusCode::FORBIDDEN),
        "BLKD" => return withheld(StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS),
        _ => json!({ "c": 0, "d": null, "dp": null, "h": 0, "l": 0, "o": 0, "pc": 0 }),
    };

    Json(quote).into_response()
}

async fn profile(headers: HeaderMap, Query(query): Query<HashMap<String, String>>) -> Response {
    if refused(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    let profile: Value = match query["symbol"].as_str() {
        "AAPL" => json!({ "name": "Apple Inc", "currency": "USD", "ticker": "AAPL" }),
        "BRKN" => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        "PRIV" => return withheld(StatusCode::FORBIDDEN),
        "LGL" => return withheld(StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS),
        // Finnhub writes an unknown currency as empty, which no number format takes.
        _ => json!({ "name": "", "currency": "" }),
    };

    Json(profile).into_response()
}

async fn candles(headers: HeaderMap, Query(query): Query<HashMap<String, String>>) -> Response {
    if refused(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    let from: i64 = query["from"].parse().expect("a number");
    let to: i64 = query["to"].parse().expect("a number");

    assert_eq!(
        (query["resolution"].as_str(), to - from),
        ("D", 30 * 24 * 60 * 60)
    );

    match query["symbol"].as_str() {
        "AAPL" => {
            Json(json!({ "s": "ok", "c": [180.0, 185.0, 190.5], "t": [1, 2, 3] })).into_response()
        }
        "CNDL" => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        "LGL" => withheld(StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS),
        _ => withheld(StatusCode::FORBIDDEN),
    }
}

/// Finnhub's refusal of a part of a symbol, of `status`.
fn withheld(status: StatusCode) -> Response {
    (
        status,
        Json(json!({ "error": "You don't have access to this resource." })),
    )
        .into_response()
}

/// The server of a store that places `tickers`, its Finnhub at `url`, with `variables` in its environment.
async fn serve(fixture: &Fixture, url: String, variables: &[(&str, &str)]) -> Server {
    fixture
        .serve_with(variables, |settings: &mut Settings| {
            settings.finnhub_api_url = url;
        })
        .await
}

#[tokio::test]
async fn quotes_each_symbol_in_its_order_and_leaves_out_one_finnhub_does_not_know()
-> quoll::Result<()> {
    let url = finnhub().await;
    let fixture =
        Fixture::new("  - { type: stock-prices, column: 3, tickers: [AIR.PA, NOPE, AAPL] }\n");
    let server = serve(&fixture, url, &[("FINNHUB_API_KEY", "finnhub-key")]).await;
    let key = server.key("stock-prices").await;

    let read = FinnhubRead {
        quotes: true,
        profiles: true,
        closes: true,
    };
    let data = server.api().services().finnhub(&key, read).await?.value;
    let profile = |symbol: &str, name: Option<&str>, currency: Option<&str>| FinnhubProfile {
        symbol: symbol.to_owned(),
        name: name.map(str::to_owned),
        currency: currency.map(str::to_owned),
    };
    let closes = |symbol: &str, closes: Vec<f64>| FinnhubCloses {
        symbol: symbol.to_owned(),
        closes: closes.into_iter().map(Float).collect(),
    };

    assert_eq!(
        data,
        FinnhubData {
            quotes: Some(vec![
                FinnhubQuote {
                    symbol: "AIR.PA".to_owned(),
                    price: Float(140.0),
                    change_percent: Float(-0.5),
                    high: Float(141.0),
                    low: Float(139.0),
                    open: Float(140.5),
                },
                FinnhubQuote {
                    symbol: "AAPL".to_owned(),
                    price: Float(190.5),
                    change_percent: Float(1.06),
                    high: Float(191.0),
                    low: Float(187.0),
                    open: Float(188.0),
                },
            ]),
            profiles: Some(vec![
                profile("AIR.PA", None, None),
                profile("NOPE", None, None),
                profile("AAPL", Some("Apple Inc"), Some("USD")),
            ]),
            closes: Some(vec![
                closes("AIR.PA", vec![]),
                closes("NOPE", vec![]),
                closes("AAPL", vec![180.0, 185.0, 190.5]),
            ]),
        }
    );

    let quotes = FinnhubRead {
        quotes: true,
        profiles: false,
        closes: false,
    };
    let quoted = server.api().services().finnhub(&key, quotes).await?.value;

    assert_eq!(
        (quoted.profiles, quoted.closes),
        (None, None),
        "the parts not asked are not read"
    );
    Ok(())
}

#[tokio::test]
async fn loads_a_card_of_10_symbols_from_a_finnhub_that_refuses_more_than_4_calls_at_once()
-> quoll::Result<()> {
    let url = limited(4).await;
    let tickers: Vec<String> = std::iter::once("AAPL".to_owned())
        .chain((1..10).map(|n| format!("S{n}")))
        .collect();
    let fixture = Fixture::new(&format!(
        "  - {{ type: stock-prices, column: 3, tickers: [{}] }}\n",
        tickers.join(", ")
    ));
    let server = serve(&fixture, url, &[("FINNHUB_API_KEY", "finnhub-key")]).await;
    let key = server.key("stock-prices").await;
    let read = FinnhubRead {
        quotes: true,
        profiles: true,
        closes: true,
    };

    // As many tickers as hangar.yml takes: 30 calls, 3 a symbol, never more than 4 in flight, so none refused.
    let data = server.api().services().finnhub(&key, read).await?.value;

    assert_eq!(data.profiles.map(|profiles| profiles.len()), Some(10));
    assert_eq!(data.closes.map(|closes| closes.len()), Some(10));
    Ok(())
}

#[tokio::test]
async fn fails_without_a_key_or_when_no_symbol_is_quoted() {
    let url = finnhub().await;
    let without_key = Fixture::new("  - { type: stock-prices, column: 3, tickers: [AAPL] }\n");
    let unknown = Fixture::new("  - { type: stock-prices, column: 3, tickers: [NOPE] }\n");

    for server in [
        serve(&without_key, url.clone(), &[]).await,
        serve(&unknown, url.clone(), &[("FINNHUB_API_KEY", "finnhub-key")]).await,
    ] {
        let key = server.key("stock-prices").await;

        assert_eq!(
            server
                .problem(&format!("/api/services/finnhub/{key}?quotes=true"))
                .await,
            (
                StatusCode::BAD_GATEWAY,
                Some("widgets.unavailable".to_owned())
            )
        );
    }
}

/// Every part.
const ALL: FinnhubRead = FinnhubRead {
    quotes: true,
    profiles: true,
    closes: true,
};

#[tokio::test]
async fn calls_a_symbol_for_each_card_that_names_it_and_once_for_the_placements_of_one_declaration()
-> quoll::Result<()> {
    let calls = Calls::default();
    let url = counting(calls.clone()).await;
    let fixture = Fixture::new(
        "  - { type: stock-prices, column: 3, tickers: [AIR.PA, AAPL] }\n  - { type: stock-prices, column: 2, \
         tickers: [AAPL] }\n  - { type: stock-prices, column: 1, tickers: [AAPL] }\n",
    );
    let server = serve(&fixture, url, &[("FINNHUB_API_KEY", "finnhub-key")]).await;

    for placement in server.placements().await {
        server.api().services().finnhub(&placement.key, ALL).await?;
    }

    assert_eq!(
        calls.get(),
        9,
        "a quote, a profile and closes per symbol of each card: AAPL's twice, the two placements of [AAPL] once"
    );
    Ok(())
}

#[tokio::test]
async fn loads_a_changed_declaration_at_its_next_read_and_not_an_unchanged_one() -> quoll::Result<()>
{
    let calls = Calls::default();
    let url = counting(calls.clone()).await;
    let unchanged = "  - { type: stock-prices, column: 2, tickers: [AIR.PA] }\n";
    let fixture = Fixture::new(&format!(
        "  - {{ type: stock-prices, column: 3, tickers: [AAPL] }}\n{unchanged}"
    ));
    let server = serve(&fixture, url, &[("FINNHUB_API_KEY", "finnhub-key")]).await;
    let read_every_card = async || -> quoll::Result<()> {
        for placement in server.placements().await {
            server.api().services().finnhub(&placement.key, ALL).await?;
        }

        Ok(())
    };

    read_every_card().await?;
    assert_eq!(calls.get(), 6);

    server
        .save_widgets(&format!(
            "  - {{ type: stock-prices, column: 3, tickers: [AAPL, AIR.PA] }}\n{unchanged}"
        ))
        .await;
    read_every_card().await?;

    assert_eq!(
        calls.get(),
        12,
        "the changed card's two symbols, and nothing for the unchanged one"
    );
    Ok(())
}

#[tokio::test]
async fn leaves_out_a_symbol_its_plan_does_not_quote() -> quoll::Result<()> {
    let url = finnhub().await;
    let fixture = Fixture::new("  - { type: stock-prices, column: 3, tickers: [SAN.MC, AAPL] }\n");
    let server = serve(&fixture, url, &[("FINNHUB_API_KEY", "finnhub-key")]).await;
    let key = server.key("stock-prices").await;
    let read = FinnhubRead {
        quotes: true,
        profiles: false,
        closes: false,
    };
    let quoted: Vec<_> = server
        .api()
        .services()
        .finnhub(&key, read)
        .await?
        .value
        .quotes
        .expect("asked")
        .into_iter()
        .map(|quote| quote.symbol)
        .collect();

    assert_eq!(quoted, ["AAPL"]);
    Ok(())
}

#[tokio::test]
async fn fails_a_card_whose_profile_or_closes_fail_rather_than_leave_them_out() {
    let url = finnhub().await;

    for (ticker, part) in [("BRKN", "profiles"), ("CNDL", "closes")] {
        let fixture = Fixture::new(&format!(
            "  - {{ type: stock-prices, column: 3, tickers: [AAPL, {ticker}] }}\n"
        ));
        let server = serve(&fixture, url.clone(), &[("FINNHUB_API_KEY", "finnhub-key")]).await;
        let key = server.key("stock-prices").await;

        assert_eq!(
            server
                .problem(&format!("/api/services/finnhub/{key}?{part}=true"))
                .await,
            (
                StatusCode::BAD_GATEWAY,
                Some("widgets.unavailable".to_owned())
            ),
            "{part}"
        );
    }
}

#[tokio::test]
async fn keeps_a_card_whole_through_a_reload_that_fails() -> quoll::Result<()> {
    let down = Down::default();
    let url = counting_down(Calls::default(), down.clone()).await;
    let fixture =
        Fixture::new("  - { type: stock-prices, column: 3, ttl: 60, tickers: [AIR.PA, AAPL] }\n");
    let server = serve(&fixture, url, &[("FINNHUB_API_KEY", "finnhub-key")]).await;
    let key = server.key("stock-prices").await;
    let read = FinnhubRead {
        quotes: true,
        profiles: true,
        closes: true,
    };
    let card = server.api().services().finnhub(&key, read).await?.value;

    keeps_through_a_failed_reload(&down, 1, Duration::from_secs(60), &card, || async {
        server
            .api()
            .services()
            .finnhub(&key, read)
            .await
            .map(|card| card.value)
    })
    .await;
    Ok(())
}

#[tokio::test]
async fn leaves_out_each_part_of_a_symbol_its_plan_refuses_or_finnhub_withholds()
-> quoll::Result<()> {
    let url = finnhub().await;
    let fixture = Fixture::new(
        "  - { type: stock-prices, column: 3, tickers: [SAN.MC, BLKD, PRIV, LGL, AAPL] }\n",
    );
    let server = serve(&fixture, url, &[("FINNHUB_API_KEY", "finnhub-key")]).await;
    let key = server.key("stock-prices").await;
    let read = FinnhubRead {
        quotes: true,
        profiles: true,
        closes: true,
    };
    let card = server.api().services().finnhub(&key, read).await?.value;
    let quoted: Vec<_> = card
        .quotes
        .expect("asked")
        .into_iter()
        .map(|quote| quote.symbol)
        .collect();
    let named: Vec<_> = card
        .profiles
        .expect("asked")
        .into_iter()
        .map(|profile| (profile.symbol, profile.name))
        .collect();
    let curves: Vec<_> = card
        .closes
        .expect("asked")
        .into_iter()
        .map(|closes| (closes.symbol, closes.closes.len()))
        .collect();

    assert_eq!(
        quoted,
        ["PRIV", "LGL", "AAPL"],
        "the quotes of a 403 and a 451 left out"
    );
    assert!(
        named.contains(&("PRIV".to_owned(), None)) && named.contains(&("LGL".to_owned(), None)),
        "the profiles of a 403 and a 451 empty: {named:?}"
    );
    assert!(
        curves.contains(&("PRIV".to_owned(), 0)) && curves.contains(&("LGL".to_owned(), 0)),
        "the closes of a 403 and a 451 empty: {curves:?}"
    );
    assert!(curves.contains(&("AAPL".to_owned(), 3)));
    Ok(())
}

#[tokio::test]
async fn shows_the_quotes_with_no_name_when_finnhub_refuses_every_profile() -> quoll::Result<()> {
    let url = finnhub().await;
    let fixture = Fixture::new("  - { type: stock-prices, column: 3, tickers: [PRIV, LGL] }\n");
    let server = serve(&fixture, url, &[("FINNHUB_API_KEY", "finnhub-key")]).await;
    let key = server.key("stock-prices").await;
    let read = FinnhubRead {
        quotes: true,
        profiles: true,
        closes: false,
    };
    let card = server.api().services().finnhub(&key, read).await?.value;
    let quoted: Vec<_> = card
        .quotes
        .expect("asked")
        .into_iter()
        .map(|quote| quote.symbol)
        .collect();
    let named: Vec<_> = card
        .profiles
        .expect("asked")
        .into_iter()
        .map(|profile| (profile.symbol, profile.name))
        .collect();

    assert_eq!(quoted, ["PRIV", "LGL"], "the quotes still show");
    assert_eq!(
        named,
        [("PRIV".to_owned(), None), ("LGL".to_owned(), None)],
        "a 403 and a 451 on every profile: no name, as a refused close gives no curve"
    );
    assert_eq!(
        server
            .problem(&format!("/api/services/finnhub/{key}?closes=true"))
            .await
            .0,
        StatusCode::OK,
        "every closes refused is the free plan: no curve"
    );
    Ok(())
}

#[tokio::test]
async fn follows_the_card_its_route_reads() {
    let fixture = Fixture::new("  - { type: stock-prices, column: 3, tickers: [AAPL] }\n");
    let calls = Calls::default();
    let server = serve(
        &fixture,
        counting(calls.clone()).await,
        &[("FINNHUB_API_KEY", "finnhub-key")],
    )
    .await;
    let key = server.key("stock-prices").await;

    // The parts not asked left out of both, as the page leaves them out.
    server
        .follows_the_card_its_route_reads(
            "finnhub",
            &key,
            "quotes=true&closes=true",
            json!({ "quotes": true, "closes": true }),
            || calls.get(),
        )
        .await;
}

#[tokio::test]
async fn tells_nothing_of_a_card_s_failed_reloads_while_it_is_served_and_a_new_stream_its_version()
-> quoll::Result<()> {
    let down = Down::default();
    let url = counting_down(Calls::default(), down.clone()).await;
    let fixture = Fixture::new("  - { type: stock-prices, column: 3, ttl: 60, tickers: [AAPL] }\n");
    let server = serve(&fixture, url, &[("FINNHUB_API_KEY", "finnhub-key")]).await;
    let key = server.key("stock-prices").await;
    let read = FinnhubRead {
        quotes: true,
        profiles: true,
        closes: false,
    };
    let request: Follow = serde_json::from_value(json!({
        "cards": [{ "service": "finnhub", "widget": key, "read": { "quotes": true, "profiles": true } }],
    }))
    .expect("a body");
    let served = server.api().services().finnhub(&key, read).await?;
    let version = served.version(&Shown::Card {
        service: "finnhub".to_owned(),
        widget: key.clone(),
    });

    let mut changes = server.api().changes().follow(&request).await?;
    let state = card_change(&mut changes).await;

    assert!(!state.failing, "the state first");
    assert_eq!(state.version.as_deref(), version);

    down.set();

    // The reload 54 s after the load, then one 2, 4, 8, 16, 32 s after each failure: six failures.
    advance(Duration::from_secs(54)).await;
    tokio::time::timeout(Duration::from_secs(5), down.failed(1))
        .await
        .expect("the reload fails");
    // Counted as it is called: its load ends, which the next wait is counted from.
    tokio::time::sleep(Duration::from_millis(100)).await;

    for (failures, wait) in (2..=6).zip([2, 4, 8, 16, 32]) {
        advance(Duration::from_secs(wait)).await;
        tokio::time::timeout(Duration::from_secs(5), down.failed(failures))
            .await
            .expect("tried again");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let told = card_changes(&mut changes, Duration::from_millis(200)).await;

    assert!(told.is_empty(), "the card is served all along: {told:?}");

    // A stream opened while the reloads fail: the card served, at its version, which the route serves.
    let mut opened = server.api().changes().follow(&request).await?;
    let state = card_change(&mut opened).await;
    let failing = server.api().services().finnhub(&key, read).await?;

    assert_eq!(failing.value, served.value, "the card kept");
    assert!(!state.failing, "the route serves it");
    assert_eq!(state.version.as_deref(), version, "its version");

    down.clear();
    advance(Duration::from_secs(60)).await;

    let told = card_changes(&mut changes, Duration::from_secs(1)).await;

    assert!(told.is_empty(), "the same card loaded again: {told:?}");
    Ok(())
}

#[tokio::test]
async fn tells_a_followed_card_whose_first_load_fails_then_loads_it_on_its_retry_with_no_reader()
-> quoll::Result<()> {
    let down = Down::default();
    let calls = Calls::default();
    let url = counting_down(calls.clone(), down.clone()).await;
    let fixture = Fixture::new("  - { type: stock-prices, column: 3, ttl: 60, tickers: [AAPL] }\n");
    let server = serve(&fixture, url, &[("FINNHUB_API_KEY", "finnhub-key")]).await;
    let key = server.key("stock-prices").await;
    let request: Follow = serde_json::from_value(json!({
        "cards": [{ "service": "finnhub", "widget": key, "read": { "quotes": true, "profiles": true } }],
    }))
    .expect("a body");

    down.set();

    // Never read: the stream loads it.
    let mut changes = server.api().changes().follow(&request).await?;

    assert!(
        card_change(&mut changes).await.failing,
        "its first load failed"
    );
    // Counted as it is called: its load ends, which the wait is counted from.
    tokio::time::sleep(Duration::from_millis(100)).await;

    down.clear();
    // Tried again 2 s after the failure.
    advance(Duration::from_secs(2)).await;

    let told = card_changes(&mut changes, Duration::from_secs(1)).await;

    assert_eq!(told.len(), 1, "{told:?}");
    assert!(!told[0].failing, "loaded on its retry");
    Ok(())
}

#[tokio::test]
async fn follows_a_card_named_twice_in_a_body_once() -> quoll::Result<()> {
    let calls = Calls::default();
    let fixture = Fixture::new("  - { type: stock-prices, column: 3, tickers: [AAPL] }\n");
    let server = serve(
        &fixture,
        counting(calls.clone()).await,
        &[("FINNHUB_API_KEY", "finnhub-key")],
    )
    .await;
    let key = server.key("stock-prices").await;
    let card = json!({ "service": "finnhub", "widget": key, "read": { "quotes": true } });
    let request: Follow = serde_json::from_value(json!({ "cards": [card, card] })).expect("a body");
    let mut changes = server.api().changes().follow(&request).await?;
    let told = card_changes(&mut changes, Duration::from_secs(2)).await;

    assert_eq!(told.len(), 1, "its state, once: {told:?}");
    assert!(!told[0].failing);
    assert_eq!(calls.get(), 1, "one quote, loaded once");
    Ok(())
}
