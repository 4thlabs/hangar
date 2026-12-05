//! tcg-collector: the cards a widget follows, as its catalog has them, and their prices, and their images, relayed.

use hangar_api::{
    Float, TcgCard, TcgCardPrices, TcgCollectorData, TcgCollectorRead, TcgDailyPrices,
    TcgFollowedCard, TcgPrices,
};
use hangar_core::FollowedCard;
use quoll::Bytes;
use serde::Deserialize;

use super::card::Card as CardOf;
use super::error::{Found, LoadError};
use super::fan_out::{FanOut, part};
use super::{Declared, Image, Service};

quoll::api! {
    /// The API of tcg-collector's web server, under `/api`. It takes no key.
    #[server(none)]
    pub(super) api TcgCollectorApi = "/api";

    pub(super) group Catalog {
        GET "/card?game={game}&product={product}" => card(game: u32, product: u32) -> Listing;
        GET "/daily?game={game}&product={product}&days={days}" => daily(game: u32, product: u32, days: u16) -> Daily;
        GET "/image?game={game}&product={product}&size={size}" => image(game: u32, product: u32, size: &str) -> Bytes;
    }
}

/// The catalog's entry of a product: `null` for one it does not know.
#[derive(Debug, Deserialize)]
pub(super) struct Listing {
    card: Option<Card>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Card {
    name: String,
    expansion: Option<String>,
    version: Option<u32>,
    trend: Option<f64>,
    low: Option<f64>,
    trend_foil: Option<f64>,
}

#[derive(Debug, Deserialize)]
pub(super) struct Daily {
    days: Vec<Day>,
}

#[derive(Debug, Deserialize)]
struct Day {
    day: String,
    trend: Option<f64>,
    low: Option<f64>,
}

/// The size of the images: a row's is 40 px wide, and `small`, 146 px, stays sharp on a screen of 3×.
const IMAGE_SIZE: &str = "small";

/// The id of a card's image, `<game>-<product>`: a product id is unique within its game alone.
fn image_id(card: &FollowedCard) -> String {
    format!("{}-{}", card.game, card.product)
}

/// The card an image id names, `None` for an id the widget never gives: each part of one to nine digits, as
/// tcg-collector's API takes it.
fn parse_image_id(id: &str) -> Option<(u32, u32)> {
    let (game, product) = id.split_once('-')?;
    let is_id = |part: &str| {
        (1..=9).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit())
    };

    if !is_id(game) || !is_id(product) {
        return None;
    }

    Some((game.parse().ok()?, product.parse().ok()?))
}

/// tcg-collector, as the widgets read it.
pub(super) struct TcgCollector;

impl CardOf for TcgCollector {
    type Read = TcgCollectorRead;
    type Data = TcgCollectorData;
    type Client = TcgCollectorApiClient;
    /// How many days the price curves cover, and the cards followed.
    type Options<'a> = (u16, &'a [FollowedCard]);

    const NAME: &'static str = "tcg-collector";

    fn shown(widget: String, read: Self::Read) -> hangar_api::ShownCard {
        hangar_api::ShownCard::TcgCollector { widget, read }
    }

    fn options<'a>(found: Declared<'a>) -> Option<(u16, &'a [FollowedCard])> {
        match found {
            Declared::TcgCollector { days, cards, .. } => Some((days, cards)),
            _ => None,
        }
    }

    /// The client of the tcg-collector of `service`, which takes no key.
    fn client(service: &Service) -> Result<TcgCollectorApiClient, LoadError> {
        service.keyless_client::<TcgCollectorApi>("tcg-collector")
    }

    /// The parts `read` asks of tcg-collector, for `cards`, their prices over `days`, read with one client. A call
    /// that fails fails the card.
    async fn load<'a>(
        client: &TcgCollectorApiClient,
        (days, cards): Self::Options<'a>,
        read: TcgCollectorRead,
    ) -> Result<TcgCollectorData, LoadError> {
        let TcgCollectorRead {
            cards: listed,
            prices,
        } = read;
        // One bound for the two parts: 2 calls a card.
        let fan_out = FanOut::new();
        let (listed, prices) = tokio::try_join!(
            part(listed.then(|| Self::cards(client, &fan_out, cards))),
            part(prices.then(|| Self::prices(client, &fan_out, days, cards))),
        )?;

        Ok(TcgCollectorData {
            cards: listed,
            prices,
        })
    }
}

impl TcgCollector {
    /// The image of the card `id` names, `None` for an id the widget never gives or a card with no image, which is
    /// common, and no failure; with `client`, the one its cards keep: an image is not kept, the browser keeps it a day.
    pub(super) async fn image(
        client: &TcgCollectorApiClient,
        id: &str,
    ) -> Result<Option<Bytes>, LoadError> {
        let Some((game, product)) = parse_image_id(id) else {
            return Ok(None);
        };

        client
            .catalog()
            .image(game, product, IMAGE_SIZE)
            .await
            .found()
            .map_err(LoadError::call("fetch an image of tcg-collector's"))
    }

    /// The catalog's entry of each of `cards`, in their order, a few asked at once.
    async fn cards(
        client: &TcgCollectorApiClient,
        fan_out: &FanOut,
        cards: &[FollowedCard],
    ) -> Result<Vec<TcgFollowedCard>, LoadError> {
        fan_out
            .each(cards.iter().map(|followed| async move {
                let (game, product) = (followed.game, followed.product);
                let listing =
                    client
                        .catalog()
                        .card(game, product)
                        .await
                        .map_err(LoadError::call(format!(
                            "read the card {} of tcg-collector",
                            image_id(followed)
                        )))?;

                Ok::<_, LoadError>(TcgFollowedCard {
                    game,
                    product,
                    image_id: Image::TcgCard(image_id(followed)).to_string(),
                    card: listing.card.map(|card| TcgCard {
                        name: card.name,
                        expansion: card.expansion,
                        version: card.version,
                        trend: card.trend.map(Float),
                        low: card.low.map(Float),
                        trend_foil: card.trend_foil.map(Float),
                    }),
                })
            }))
            .await
    }

    /// The prices over `days` of each of `cards`, in their order, a few asked at once.
    async fn prices(
        client: &TcgCollectorApiClient,
        fan_out: &FanOut,
        days: u16,
        cards: &[FollowedCard],
    ) -> Result<TcgPrices, LoadError> {
        let curves =
            fan_out
                .each(cards.iter().map(|followed| async move {
                    let (game, product) = (followed.game, followed.product);
                    let daily = client.catalog().daily(game, product, days).await.map_err(
                        LoadError::call(format!(
                            "read the prices of the card {} of tcg-collector",
                            image_id(followed)
                        )),
                    )?;

                    Ok::<_, LoadError>(TcgCardPrices {
                        game,
                        product,
                        history: daily
                            .days
                            .into_iter()
                            .map(|day| TcgDailyPrices {
                                day: day.day,
                                trend: day.trend.map(Float),
                                low: day.low.map(Float),
                            })
                            .collect(),
                    })
                }))
                .await?;

        Ok(TcgPrices {
            days,
            cards: curves,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::parse_image_id;

    #[test]
    fn reads_an_image_id_of_two_numbers_of_nine_digits_at_most() {
        assert_eq!(parse_image_id("21-755143"), Some((21, 755_143)));

        for id in ["21", "21-", "-1", "1-2-3", "1234567890-1", "a-1", "1.5-2"] {
            assert_eq!(parse_image_id(id), None, "{id}");
        }
    }
}
