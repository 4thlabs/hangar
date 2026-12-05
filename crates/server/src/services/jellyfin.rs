//! Jellyfin: what the server holds, and what was added to it last, each a part of its own, and the posters, relayed.

use std::collections::HashMap;

use hangar_api::{JellyfinCounts, JellyfinData, JellyfinItem, JellyfinRead, Limit};
use quoll::Bytes;
use serde::Deserialize;

use super::card::Card;
use super::error::{Found, LoadError};
use super::fan_out::part;
use super::{Declared, Image, Service};

quoll::api! {
    /// Jellyfin's API, at the root. Its key goes in `Authorization: MediaBrowser Token="..."`, the one form Jellyfin
    /// takes since 10.11 turned its legacy headers off: the client adds it to each of its calls.
    #[server(none)]
    pub(super) api JellyfinApi = "";

    pub(super) group Items {
        GET "/Items/Counts" => counts() -> Counts;
        GET "/Users" => users() -> Vec<User>;
        GET "/Items/Latest?userId={user}&limit={limit}&includeItemTypes={types}&groupItems={grouped}&enableImageTypes={images}"
            => latest(user: &str, limit: u32, types: &str, grouped: bool, images: &str) -> Vec<Item>;
        GET "/Items/{id}/Images/Primary" => poster(id: &str) -> Bytes;
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(super) struct Counts {
    movie_count: u64,
    series_count: u64,
    episode_count: u64,
    song_count: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct User {
    id: String,
    name: String,
}

/// An item, with the fields a card may read.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct Item {
    id: String,
    name: String,
    #[serde(rename = "Type")]
    kind: String,
    series_id: Option<String>,
    series_name: Option<String>,
    album_artist: Option<String>,
    production_year: Option<u32>,
    /// The images it carries: one without `Primary` has no poster of its own.
    #[serde(default)]
    image_tags: HashMap<String, String>,
    /// The item whose poster stands for its own, an episode's series say.
    parent_primary_image_item_id: Option<String>,
}

impl From<Item> for JellyfinItem {
    /// The item as Jellyfin gives it, its poster named for the relay: its own, else the one that stands for it.
    fn from(item: Item) -> Self {
        let poster = if item.image_tags.contains_key("Primary") {
            Some(item.id.clone())
        } else {
            item.parent_primary_image_item_id
        };

        Self {
            id: item.id,
            kind: item.kind,
            name: item.name,
            series_id: item.series_id,
            series_name: item.series_name,
            album_artist: item.album_artist,
            production_year: item.production_year,
            image_id: poster.map(|poster| Image::JellyfinPoster(poster).to_string()),
        }
    }
}

/// Jellyfin, as the widgets read it.
pub(super) struct Jellyfin;

impl Card for Jellyfin {
    type Read = JellyfinRead;
    type Data = JellyfinData;
    type Client = JellyfinApiClient;
    /// The user whose latest items are read.
    type Options<'a> = &'a str;

    const NAME: &'static str = "Jellyfin";

    fn shown(widget: String, read: Self::Read) -> hangar_api::ShownCard {
        hangar_api::ShownCard::Jellyfin { widget, read }
    }

    fn options<'a>(found: Declared<'a>) -> Option<&'a str> {
        match found {
            Declared::Jellyfin { user, .. } => Some(user),
            _ => None,
        }
    }

    /// The client of `service`, which sends its key as `MediaBrowser Token="..."`, written by hand: quoll's header
    /// schemes cannot say the form of a value.
    ///
    /// # Errors
    ///
    /// When the client cannot be built, or the key cannot go in a header, as one with a line break.
    fn client(service: &Service) -> Result<JellyfinApiClient, LoadError> {
        let Some(key) = service.key() else {
            return service.keyless_client::<JellyfinApi>("Jellyfin");
        };
        let credential =
            Service::authorization(&format!("MediaBrowser Token=\"{key}\""), "Jellyfin")?;

        service.client::<JellyfinApi>("Jellyfin", Some(credential))
    }

    /// The parts `read` asks of Jellyfin, the latest items those `user` may see. A part that fails fails the card.
    async fn load<'a>(
        client: &JellyfinApiClient,
        user: Self::Options<'a>,
        read: JellyfinRead,
    ) -> Result<JellyfinData, LoadError> {
        // Destructured whole, built whole: a part added to the read is a compile error here.
        let JellyfinRead { counts, latest } = read;
        let (counts, latest) = tokio::try_join!(
            part(counts.then(|| Self::counts(client))),
            part(latest.map(|limit| Self::latest(client, user, limit))),
        )?;

        Ok(JellyfinData { counts, latest })
    }
}

impl Jellyfin {
    /// What "latest" mixes, as Glance's widget does.
    const TYPES: &str = "Movie,Episode,MusicAlbum";

    /// The poster of the item `id`, `None` when Jellyfin has none, with `client`, the one its cards keep: an image is
    /// not kept, the browser keeps it a day.
    pub(super) async fn poster(
        client: &JellyfinApiClient,
        id: &str,
    ) -> Result<Option<Bytes>, LoadError> {
        client
            .items()
            .poster(id)
            .await
            .found()
            .map_err(LoadError::call("fetch a poster of Jellyfin's"))
    }

    /// What the Jellyfin holds.
    async fn counts(client: &JellyfinApiClient) -> Result<JellyfinCounts, LoadError> {
        let counts = client
            .items()
            .counts()
            .await
            .map_err(LoadError::call("count Jellyfin's items"))?;

        Ok(JellyfinCounts {
            movies: counts.movie_count,
            series: counts.series_count,
            episodes: counts.episode_count,
            songs: counts.song_count,
        })
    }

    /// The `limit` items added last that `user` may see, grouped as Jellyfin groups them: Jellyfin has no latest of the
    /// whole server.
    async fn latest(
        client: &JellyfinApiClient,
        user: &str,
        limit: Limit<100>,
    ) -> Result<Vec<JellyfinItem>, LoadError> {
        let items = client.items();
        let users = items
            .users()
            .await
            .map_err(LoadError::call("list Jellyfin's users"))?;
        // Naming the operator's typo beats a card that only says it could not load.
        let account = users
            .into_iter()
            .find(|candidate| candidate.name == user)
            .ok_or_else(|| LoadError::refused(format!("Jellyfin has no user named {user}")))?;
        let latest = items
            .latest(&account.id, limit.get(), Self::TYPES, true, "Primary")
            .await
            .map_err(LoadError::call("list Jellyfin's latest items"))?;

        Ok(latest.into_iter().map(JellyfinItem::from).collect())
    }
}
