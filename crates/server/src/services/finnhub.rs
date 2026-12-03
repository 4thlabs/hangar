//! Finnhub's public API: each symbol's quote, profile and closes, each kept per symbol, so that every placement shares
//! them. Finnhub's free plan gives 60 calls a minute: each symbol's calls are made again once a `ttl` passes, 30 minutes
//! by default, and a longer one asks less often. A part of a symbol that Finnhub's plan refuses or Finnhub withholds,
//! a 401, a 403 or a 451, is left out: a symbol Finnhub cannot quote is left out of a card, one whose profile is refused
//! shows no name, one whose closes are refused no curve. Any other failure fails the card, which keeps its last value.

use std::sync::Arc;
use std::time::Duration;

use futures::future::{self, OptionFuture};
use hangar_api::{FinnhubCloses, FinnhubData, FinnhubProfile, FinnhubQuote, FinnhubRead};
use http::StatusCode;
use jiff::Timestamp;
use quoll::client;
use serde::Deserialize;

use super::cache::Part;
use super::clients::Clients;
use super::error::{LoadError, is_withheld};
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
    /// The quote of each symbol, `None` for one Finnhub cannot quote, kept as any answer is.
    quotes: Part<String, Option<FinnhubQuote>>,
    profiles: Part<String, FinnhubProfile>,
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
        let quoted: Vec<_> = quotes.into_iter().flatten().collect();

        if quoted.is_empty() && !symbols.is_empty() {
            return Err(Arc::new(LoadError::refused(format!(
                "Finnhub quoted none of the symbols: {}",
                symbols.join(", ")
            ))));
        }

        Ok(quoted)
    }

    /// The quote of `symbol`; `None` for a symbol Finnhub does not know, which it quotes at 0, and for one its plan
    /// does not quote, as some markets' on the free plan.
    async fn quote(
        &self,
        locator: &Locator,
        symbol: &str,
    ) -> Result<Option<FinnhubQuote>, Arc<LoadError>> {
        let owned = symbol.to_owned();

        self.quotes
            .get(
                locator,
                &self.clients,
                owned.clone(),
                move |client| async move {
                    let quote = Self::granted(client.quotes().quote(&owned).await, &owned, "quote")
                        .map_err(LoadError::call(format!("quote {owned} on Finnhub")))?;
                    let Some(quote) = quote else {
                        return Ok(None);
                    };
                    let Some(change_percent) = quote.dp else {
                        tracing::warn!(
                            symbol = owned,
                            "leaving a symbol Finnhub does not know out of its quotes"
                        );

                        return Ok(None);
                    };

                    Ok(Some(FinnhubQuote {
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
    /// one its plan refuses is empty too: its stock shows with no name and a bare price. Any other failure fails the
    /// card, which keeps its last value.
    async fn profiles(
        &self,
        locator: &Locator,
        symbols: &[String],
    ) -> Result<Vec<FinnhubProfile>, Arc<LoadError>> {
        future::try_join_all(symbols.iter().map(|symbol| self.profile(locator, symbol))).await
    }

    /// The profile of `symbol`, a field Finnhub leaves empty as `None`.
    async fn profile(
        &self,
        locator: &Locator,
        symbol: &str,
    ) -> Result<FinnhubProfile, Arc<LoadError>> {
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
                            )))?
                            .unwrap_or_default();

                    Ok(FinnhubProfile {
                        name: Self::given(profile.name),
                        currency: Self::given(profile.currency),
                        symbol: owned,
                    })
                },
            )
            .await
    }

    /// What a call of `symbol`'s `part` gave, `None` when Finnhub's plan refuses it, a 401 or a 403, as the free plan
    /// refuses some markets' quotes and every symbol's closes, or withholds the symbol, a 451: a fact of the data,
    /// logged, which the card shows without.
    ///
    /// # Errors
    ///
    /// The call's error, when it is no refusal of the plan.
    fn granted<T>(
        answer: Result<T, quoll::Error>,
        symbol: &str,
        part: &str,
    ) -> Result<Option<T>, quoll::Error> {
        match answer {
            Ok(value) => Ok(Some(value)),
            Err(error)
                if error.status().is_some_and(|status| {
                    status == StatusCode::UNAUTHORIZED || is_withheld(status)
                }) =>
            {
                tracing::warn!(
                    symbol,
                    part,
                    error = %Failure::chain(&error),
                    "Finnhub's plan refuses a part of a symbol: the card shows the symbol without it"
                );

                Ok(None)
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

                    match candles {
                        Some(candles) if candles.s == "ok" => Ok(candles.c),
                        Some(_) | None => Ok(Vec::new()),
                    }
                },
            )
            .await
    }
}
