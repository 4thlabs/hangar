//! Miniflux: how many entries are unread, and the newest.

use hangar_api::{Limit, MinifluxData, MinifluxEntry, MinifluxRead};
use quoll::client;
use serde::Deserialize;

use super::card::Card;
use super::error::LoadError;
use super::fan_out::part;
use super::{Declared, Service};

quoll::api! {
    /// Miniflux's API, under `/v1`.
    #[server(none)]
    pub(super) api MinifluxApi = "/v1";

    /// A Miniflux API token.
    pub(super) scheme Token = header "X-Auth-Token";

    #[auth(Token)]
    pub(super) group Reader {
        GET "/entries?status={status}&order={order}&direction={direction}&limit={limit}"
            => entries(
                status: Option<&str>,
                order: Option<&str>,
                direction: Option<&str>,
                limit: u32,
            ) -> Entries;
    }
}

/// A page of entries, and how many the filter matches whatever the limit.
#[derive(Debug, Deserialize)]
pub(super) struct Entries {
    total: u64,
    entries: Vec<Entry>,
}

/// An entry, with the fields the card reads.
#[derive(Debug, Deserialize)]
struct Entry {
    id: u64,
    title: String,
    url: String,
    published_at: String,
    /// `read`, `unread` or `removed`.
    status: String,
    feed: Feed,
}

#[derive(Debug, Deserialize)]
struct Feed {
    title: String,
}

/// The status of an entry not read yet, and the filter of those.
const UNREAD: &str = "unread";

/// Miniflux, as the widgets read it.
pub(super) struct Miniflux;

impl Card for Miniflux {
    type Read = MinifluxRead;
    type Data = MinifluxData;
    type Client = MinifluxApiClient;
    type Options<'a> = ();

    const NAME: &'static str = "Miniflux";

    fn shown(widget: String, read: Self::Read) -> hangar_api::ShownCard {
        hangar_api::ShownCard::Miniflux { widget, read }
    }

    fn options<'a>(found: Declared<'a>) -> Option<()> {
        match found {
            Declared::Miniflux(_) => Some(()),
            _ => None,
        }
    }

    /// The client of the Miniflux of `service`, with its token.
    fn client(service: &Service) -> Result<MinifluxApiClient, LoadError> {
        service.client::<MinifluxApi>("Miniflux", service.key().map(client::key::<Token>))
    }

    /// The parts `read` asks of the Miniflux.
    async fn load<'a>(
        client: &MinifluxApiClient,
        (): Self::Options<'a>,
        read: MinifluxRead,
    ) -> Result<MinifluxData, LoadError> {
        let MinifluxRead { unread, entries } = read;
        let (unread, entries) = tokio::try_join!(
            part(unread.then(|| Self::unread(client))),
            part(entries.map(|limit| Self::entries(client, limit))),
        )?;

        Ok(MinifluxData { unread, entries })
    }
}

impl Miniflux {
    /// How many entries are unread: Miniflux gives the count of a filter whatever its limit, so one unread entry is
    /// enough to count them.
    async fn unread(client: &MinifluxApiClient) -> Result<u64, LoadError> {
        let unread = client
            .reader()
            .entries(Some(UNREAD), None, None, 1)
            .await
            .map_err(LoadError::call("count Miniflux's unread entries"))?;

        Ok(unread.total)
    }

    /// The `limit` newest entries, read or not, newest first.
    async fn entries(
        client: &MinifluxApiClient,
        limit: Limit<100>,
    ) -> Result<Vec<MinifluxEntry>, LoadError> {
        let newest = client
            .reader()
            .entries(None, Some("published_at"), Some("desc"), limit.get())
            .await
            .map_err(LoadError::call("list Miniflux's newest entries"))?;

        Ok(newest
            .entries
            .into_iter()
            .map(|entry| MinifluxEntry {
                is_unread: entry.status == UNREAD,
                id: entry.id,
                title: entry.title,
                url: entry.url,
                feed_title: entry.feed.title,
                published_at: entry.published_at,
            })
            .collect())
    }
}
