//! Finnhub's public API: each symbol's quote, profile and closes, each kept per symbol, so that every placement shares
//! them. Finnhub's free plan gives 60 calls a minute: each symbol's calls are made again once a `ttl` passes, 30 minutes
//! by default, and a longer one asks less often. A part of a symbol that Finnhub's plan refuses or Finnhub withholds,
//! a 401, a 403 or a 451, is left out: a symbol Finnhub cannot quote is left out of a card, one whose profile is refused
//! shows no name, one whose closes are refused no curve. Any other failure fails the card, which keeps its last value.

use std::sync::Arc;
use std::time::Duration;

use futures::future::{self, OptionFuture};
use hangar_api::{FinnhubCloses, FinnhubData, FinnhubProfile, FinnhubQuote, FinnhubRead};
use jiff::Timestamp;
use quoll::client;
use serde::Deserialize;

use super::cache::Part;
use super::clients::Clients;
use super::error::{LoadError, Missing, gathered, is_withheld};
use super::{Locator, Service};
use crate::failure::Failure;

quoll::api! {
    /// Finnhub's API, under `/api/v1`.
    #[server(none)]
    api FinnhubApi = "/api/v1";

    /// A Finnhub API key.
    scheme Token = header "X-Finnhub-Token";

    #[auth(Token)]
    group Quotes {
        /// A symbol Finnhub does not know is quoted at zeros, its changes `null`, rather than refused.
        GET "/quote?symbol={symbol}" => quote(symbol: &str) -> Quote;
        /// One object, empty for a symbol of no profile.
        GET "/stock/profile2?symbol={symbol}" => profile(symbol: &str) -> Profile;
        GET "/stock/candle?symbol={symbol}&resolution={resolution}&from={from}&to={to}"
            => candles(symbol: &str, resolution: &str, from: i64, to: i64) -> Candles;
    }
}

/// A quote, with the fields the card reads.
#[derive(Debug, Deserialize)]
struct Quote {
    /// The last price.
    c: f64,
    /// The change since the previous close, in percent; `null` for a symbol Finnhub does not know.
    dp: Option<f64>,
    /// The day's high.
    h: f64,
    /// The day's low.
    l: f64,
    /// The day's open.
    o: f64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Profile {
    name: Option<String>,
    currency: Option<String>,
}

/// The daily candles: `s` is `no_data` for a range with no day of trading.
#[derive(Debug, Deserialize)]
struct Candles {
    s: String,
    #[serde(default)]
    c: Vec<f64>,
}

/// Finnhub, as the widgets read it: its client, and each symbol's parts, kept by symbol.
#[derive(Debug)]
pub(super) struct Finnhub {
    clients: Arc<Clients<FinnhubApiClient>>,
    /// The quote of each symbol, or why Finnhub gave none, kept as any answer is.
    quotes: Part<String, Result<FinnhubQuote, Missing>>,
    /// The profile of each symbol, or the refusal of its plan.
    profiles: Part<String, Result<FinnhubProfile, Missing>>,
    closes: Part<String, Vec<f64>>,
}

impl Finnhub {
    /// The period the curve covers.
    const CLOSES_PERIOD: Duration = Duration::from_secs(30 * 24 * 60 * 60);

    /// No client and no part kept yet.
    pub(super) fn new() -> Self {
        Self {
            clients: Clients::new(Self::client),
            quotes: Part::new("Finnhub quote"),
            profiles: Part::new("Finnhub profile"),
            closes: Part::new("Finnhub closes"),
        }
    }

    /// The parts `read` asks of Finnhub, for `symbols`.
    pub(super) async fn read(
        &self,
        locator: &Locator,
        symbols: &[String],
        read: FinnhubRead,
    ) -> Result<FinnhubData, Arc<LoadError>> {
        let FinnhubRead {
            quotes,
            profiles,
            closes,
        } = read;
        let (quotes, profiles, closes) = tokio::join!(
            OptionFuture::from(quotes.then(|| self.quotes(locator, symbols))),
            OptionFuture::from(profiles.then(|| self.profiles(locator, symbols))),
            OptionFuture::from(closes.then(|| self.closes(locator, symbols))),
        );

        Ok(FinnhubData {
            quotes: quotes.transpose()?,
            profiles: profiles.transpose()?,
            closes: closes.transpose()?,
        })
    }

    /// The client of Finnhub at the address of `service`, with its key, which Finnhub asks of every call.
    fn client(service: &Service) -> Result<FinnhubApiClient, LoadError> {
        let Some(key) = service.key() else {
            return Err(LoadError::refused(
                "FINNHUB_API_KEY is not set: the stocks card needs a Finnhub API key",
            ));
        };

        service.client::<FinnhubApi>("Finnhub", Some(client::key::<Token>(key)))
    }

    /// The quote of each of `symbols`, in their order. A symbol Finnhub cannot quote is left out, a fact of the data;
    /// when none can be quoted, the part fails. Any other failure fails the card, which keeps its last value.
    async fn quotes(
        &self,
        locator: &Locator,
        symbols: &[String],
    ) -> Result<Vec<FinnhubQuote>, Arc<LoadError>> {
        let quotes =
            future::try_join_all(symbols.iter().map(|symbol| self.quote(locator, symbol))).await?;
        let mut quoted = Vec::with_capacity(quotes.len());
        let mut refused = None;

        for quote in quotes {
            match quote {
                Ok(quote) => quoted.push(quote),
                Err(Missing::Withheld(error)) => refused = Some(error),
                Err(Missing::Absent) => {}
            }
        }

        if !quoted.is_empty() || symbols.is_empty() {
            return Ok(quoted);
        }

        let joined = symbols.join(", ");

        Err(Arc::new(match refused {
            Some(error) => {
                LoadError::call(format!("quote any of the symbols on Finnhub: {joined}"))(error)
            }
            None => LoadError::refused(format!("Finnhub knows none of the symbols: {joined}")),
        }))
    }

    /// The quote of `symbol`, or why Finnhub gave none: a symbol it does not know, which it quotes at 0, or one its
    /// plan does not quote, as some markets' on the free plan.
    async fn quote(
        &self,
        locator: &Locator,
        symbol: &str,
    ) -> Result<Result<FinnhubQuote, Missing>, Arc<LoadError>> {
        let owned = symbol.to_owned();

        self.quotes
            .get(
                locator,
                &self.clients,
                owned.clone(),
                move |client| async move {
                    let quote = Self::granted(client.quotes().quote(&owned).await, &owned, "quote")
                        .map_err(LoadError::call(format!("quote {owned} on Finnhub")))?;
                    let quote = match quote {
                        Ok(quote) => quote,
                        Err(refused) => return Ok(Err(refused)),
                    };
                    let Some(change_percent) = quote.dp else {
                        tracing::warn!(
                            symbol = owned,
                            "leaving a symbol Finnhub does not know out of its quotes"
                        );

                        return Ok(Err(Missing::Absent));
                    };

                    Ok(Ok(FinnhubQuote {
                        symbol: owned,
                        price: quote.c,
                        change_percent,
                        high: quote.h,
                        low: quote.l,
                        open: quote.o,
                    }))
                },
            )
            .await
    }

    /// The profile of each of `symbols`, in their order. Finnhub answers an empty one for a symbol it has none of, and
    /// one its plan refuses is empty too, on some of the symbols: its stock shows with no name and a bare price. Any
    /// other failure fails the card, which keeps its last value, and so does a refusal of every symbol's, of the key
    /// rather than of the data.
    async fn profiles(
        &self,
        locator: &Locator,
        symbols: &[String],
    ) -> Result<Vec<FinnhubProfile>, Arc<LoadError>> {
        let profiles =
            future::try_join_all(symbols.iter().map(|symbol| self.profile(locator, symbol)))
                .await?;

        gathered(
            profiles
                .iter()
                .map(|profile| profile.as_ref().map(|_| ()).map_err(Missing::clone)),
            || {
                format!(
                    "read the profile of any of the symbols on Finnhub: {}",
                    symbols.join(", ")
                )
            },
        )?;

        Ok(profiles
            .into_iter()
            .zip(symbols)
            .map(|(profile, symbol)| {
                profile.unwrap_or_else(|_| FinnhubProfile {
                    symbol: symbol.clone(),
                    name: None,
                    currency: None,
                })
            })
            .collect())
    }

    /// The profile of `symbol`, a field Finnhub leaves empty as `None`, or the refusal of its plan.
    async fn profile(
        &self,
        locator: &Locator,
        symbol: &str,
    ) -> Result<Result<FinnhubProfile, Missing>, Arc<LoadError>> {
        let owned = symbol.to_owned();

        self.profiles
            .get(
                locator,
                &self.clients,
                owned.clone(),
                move |client| async move {
                    let profile =
                        Self::granted(client.quotes().profile(&owned).await, &owned, "profile")
                            .map_err(LoadError::call(format!(
                                "read the profile of {owned} on Finnhub"
                            )))?;

                    Ok(profile.map(|profile| FinnhubProfile {
                        name: Self::given(profile.name),
                        currency: Self::given(profile.currency),
                        symbol: owned,
                    }))
                },
            )
            .await
    }

    /// What a call of `symbol`'s `part` gave, or the refusal Finnhub answered, when its plan refuses the part, a 403,
    /// as the free plan refuses some markets' quotes and every symbol's closes, or it withholds the symbol, a 451: a
    /// fact of the data, logged, which the card shows without. A 401, a key Finnhub refuses, is no fact: it fails.
    ///
    /// # Errors
    ///
    /// The call's error, when it is no refusal of the plan.
    fn granted<T>(
        answer: Result<T, quoll::Error>,
        symbol: &str,
        part: &str,
    ) -> Result<Result<T, Missing>, quoll::Error> {
        match answer {
            Ok(value) => Ok(Ok(value)),
            Err(error) if error.status().is_some_and(is_withheld) => {
                tracing::warn!(
                    symbol,
                    part,
                    error = %Failure::chain(&error),
                    "Finnhub's plan refuses a part of a symbol: the card shows the symbol without it"
                );

                Ok(Err(Missing::Withheld(Arc::new(error))))
            }
            Err(error) => Err(error),
        }
    }

    /// A field of a profile, `None` when Finnhub leaves it empty: a currency of `""` is none.
    fn given(field: Option<String>) -> Option<String> {
        field.filter(|field| !field.trim().is_empty())
    }

    /// The daily closes of each of `symbols` over the last month, in their order.
    async fn closes(
        &self,
        locator: &Locator,
        symbols: &[String],
    ) -> Result<Vec<FinnhubCloses>, Arc<LoadError>> {
        let closes =
            future::try_join_all(symbols.iter().map(|symbol| self.closes_of(locator, symbol)))
                .await?;

        Ok(symbols
            .iter()
            .zip(closes)
            .map(|(symbol, closes)| FinnhubCloses {
                symbol: symbol.clone(),
                closes,
            })
            .collect())
    }

    /// The daily closes of `symbol` over the last month. The free plan refuses them: the card then shows no curve, but
    /// the quote still, and the refusal is kept as a curve would be. Any other failure fails the card.
    async fn closes_of(&self, locator: &Locator, symbol: &str) -> Result<Vec<f64>, Arc<LoadError>> {
        let owned = symbol.to_owned();

        self.closes
            .get(
                locator,
                &self.clients,
                owned.clone(),
                move |client| async move {
                    let to = Timestamp::now().as_second();
                    let from = to - Self::CLOSES_PERIOD.as_secs() as i64;
                    let candles = client.quotes().candles(&owned, "D", from, to).await;
                    let candles = Self::granted(candles, &owned, "closes").map_err(
                        LoadError::call(format!("read the closes of {owned} on Finnhub")),
                    )?;

                    // No curve for a range with no day of trading, nor for closes the plan refuses.
                    match candles {
                        Ok(candles) if candles.s == "ok" => Ok(candles.c),
                        _ => Ok(Vec::new()),
                    }
                },
            )
            .await
    }
}

#[cfg(test)]
mod tests {
    use axum::Json;
    use axum::extract::Query;
    use axum::response::{IntoResponse, Response};
    use axum::routing::get;
    use http::StatusCode;
    use serde_json::json;
    use std::collections::HashMap;

    use super::Finnhub;
    use crate::failure::Failure;
    use crate::services::tests::fixed_locator;

    /// A Finnhub on port 0 whose plan quotes no `SAN.MC`, a 403, that knows no `NOPE`, and that refuses the key for
    /// `REVOKED`, a 401. Its URL.
    async fn finnhub() -> String {
        async fn quote(Query(query): Query<HashMap<String, String>>) -> Response {
            match query["symbol"].as_str() {
                "SAN.MC" => (
                    StatusCode::FORBIDDEN,
                    Json(json!({ "error": "You don't have access to this resource." })),
                )
                    .into_response(),
                "REVOKED" => (
                    StatusCode::UNAUTHORIZED,
                    Json(json!({ "error": "Invalid API key" })),
                )
                    .into_response(),
                _ => Json(json!({ "c": 0, "dp": null, "h": 0, "l": 0, "o": 0 })).into_response(),
            }
        }

        quoll::test::spawn(axum::Router::new().route("/api/v1/quote", get(quote))).await
    }

    #[tokio::test]
    async fn fails_a_card_quoted_for_none_of_its_symbols_with_the_refusal_as_its_cause() {
        let url = finnhub().await;
        let symbols = |symbols: &[&str]| {
            symbols
                .iter()
                .map(|&symbol| symbol.to_owned())
                .collect::<Vec<_>>()
        };
        let failure = |symbols: Vec<String>| {
            let url = url.clone();

            async move {
                let error = Finnhub::new()
                    .quotes(&fixed_locator(&url), &symbols)
                    .await
                    .expect_err("no symbol quoted");

                Failure::chain(&*error)
            }
        };

        let refused = failure(symbols(&["NOPE", "SAN.MC"])).await;

        assert!(
            refused.starts_with("could not quote any of the symbols on Finnhub: NOPE, SAN.MC: ")
                && refused.contains("403"),
            "{refused}"
        );
        assert_eq!(
            failure(symbols(&["NOPE"])).await,
            "Finnhub knows none of the symbols: NOPE"
        );
    }

    #[tokio::test]
    async fn fails_a_card_whose_key_finnhub_refuses_with_the_refusal_as_its_cause() {
        let url = finnhub().await;
        let error = Finnhub::new()
            .quotes(
                &fixed_locator(&url),
                &["AAPL".to_owned(), "REVOKED".to_owned()],
            )
            .await
            .expect_err("a 401 is no refusal of the plan");
        let chain = Failure::chain(&*error);

        assert!(
            chain.starts_with("could not quote REVOKED on Finnhub: ") && chain.contains("401"),
            "{chain}"
        );
    }
}
