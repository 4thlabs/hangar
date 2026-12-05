//! What a page follows of what it shows: one stream per page, which tells it when to read a value again, and whether
//! the value's route fails. A notice carries no value: each value's route stays its one source.

use quoll::Events;
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, de};

use crate::{
    BackrestRead, BeszelRead, FinnhubRead, ForgejoRead, FrigateRead, GithubRead, GluetunRead,
    JellyfinRead, MinifluxRead, TcgCollectorRead,
};

/// What a page follows of the values the server reloads only while a page follows them: the cards it shows, and the
/// swarm. The containers, the images, the overview and the batches are told to every stream.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Follow {
    /// The cards the page shows, each as its route reads it, 100 at most: a body with more is refused. A card named
    /// twice is followed once.
    #[serde(deserialize_with = "Follow::capped")]
    #[schemars(length(max = Follow::MOST_CARDS))]
    pub cards: Vec<ShownCard>,
    /// Whether the page shows the swarm.
    pub swarm: bool,
}

impl Follow {
    /// The most cards a stream follows: a dashboard places a few dozen, and each card followed stays loaded, and
    /// reloaded, until its stream closes.
    pub const MOST_CARDS: usize = 100;

    /// The cards of a body, refused past [`MOST_CARDS`](Self::MOST_CARDS).
    fn capped<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<ShownCard>, D::Error> {
        let cards = Vec::<ShownCard>::deserialize(deserializer)?;

        if cards.len() > Self::MOST_CARDS {
            return Err(de::Error::custom(format!(
                "expected {} cards at most, not {}",
                Self::MOST_CARDS,
                cards.len()
            )));
        }

        Ok(cards)
    }
}

/// A card a page shows: its service, as its route names it, the key of its placement, and its read, the query of its
/// route. A card is followed only when its read is the one the route was given, field for field.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "service", rename_all = "kebab-case")]
pub enum ShownCard {
    /// A card of `GET /services/backrest/{widget}`.
    Backrest {
        /// The placement's key.
        widget: String,
        /// The read.
        read: BackrestRead,
    },
    /// A card of `GET /services/beszel/{widget}`.
    Beszel {
        /// The placement's key.
        widget: String,
        /// The read.
        read: BeszelRead,
    },
    /// A card of `GET /services/finnhub/{widget}`.
    Finnhub {
        /// The placement's key.
        widget: String,
        /// The read.
        read: FinnhubRead,
    },
    /// A card of `GET /services/forgejo/{widget}`.
    Forgejo {
        /// The placement's key.
        widget: String,
        /// The read.
        read: ForgejoRead,
    },
    /// A card of `GET /services/frigate/{widget}`.
    Frigate {
        /// The placement's key.
        widget: String,
        /// The read.
        read: FrigateRead,
    },
    /// A card of `GET /services/github/{widget}`.
    Github {
        /// The placement's key.
        widget: String,
        /// The read.
        read: GithubRead,
    },
    /// A card of `GET /services/gluetun/{widget}`.
    Gluetun {
        /// The placement's key.
        widget: String,
        /// The read.
        read: GluetunRead,
    },
    /// A card of `GET /services/jellyfin/{widget}`.
    Jellyfin {
        /// The placement's key.
        widget: String,
        /// The read.
        read: JellyfinRead,
    },
    /// A card of `GET /services/miniflux/{widget}`.
    Miniflux {
        /// The placement's key.
        widget: String,
        /// The read.
        read: MinifluxRead,
    },
    /// A card of `GET /services/tcg-collector/{widget}`.
    TcgCollector {
        /// The placement's key.
        widget: String,
        /// The read.
        read: TcgCollectorRead,
    },
}

impl ShownCard {
    /// Its service, as its route and [`Shown::Card`] name it: `finnhub`, `tcg-collector`.
    pub fn service(&self) -> &'static str {
        match self {
            Self::Backrest { .. } => "backrest",
            Self::Beszel { .. } => "beszel",
            Self::Finnhub { .. } => "finnhub",
            Self::Forgejo { .. } => "forgejo",
            Self::Frigate { .. } => "frigate",
            Self::Github { .. } => "github",
            Self::Gluetun { .. } => "gluetun",
            Self::Jellyfin { .. } => "jellyfin",
            Self::Miniflux { .. } => "miniflux",
            Self::TcgCollector { .. } => "tcg-collector",
        }
    }

    /// The key of its placement.
    pub fn widget(&self) -> &str {
        match self {
            Self::Backrest { widget, .. }
            | Self::Beszel { widget, .. }
            | Self::Finnhub { widget, .. }
            | Self::Forgejo { widget, .. }
            | Self::Frigate { widget, .. }
            | Self::Github { widget, .. }
            | Self::Gluetun { widget, .. }
            | Self::Jellyfin { widget, .. }
            | Self::Miniflux { widget, .. }
            | Self::TcgCollector { widget, .. } => widget,
        }
    }

    /// What the stream names it.
    pub fn shown(&self) -> Shown {
        Shown::Card {
            service: self.service().to_owned(),
            widget: self.widget().to_owned(),
        }
    }
}

/// A value a page shows, as the stream names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[non_exhaustive]
pub enum Shown {
    /// The containers, or the store's apps: the projects and each project's detail.
    Containers,
    /// The images, or what the registries served at an image check: which apps have an update.
    Images,
    /// The usage of the whole host.
    Overview,
    /// The compose batches, as one starts or ends.
    Batches,
    /// The swarm, its nodes and its stacks.
    Swarm,
    /// A card: `service` as its route names it (`finnhub`, `tcg-collector`), `widget` its placement's key.
    Card {
        /// The service.
        service: String,
        /// The placement's key.
        widget: String,
    },
}

/// What the stream tells of a value: read it again, unless its route fails, which the page marks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Change {
    /// The value.
    #[serde(flatten)]
    pub shown: Shown,
    /// Its route fails: the server serves no value of it, as its loads fail and nothing it kept is still served. The
    /// page keeps the value it has, with a "disconnected" mark, until one is served. A reload that fails while a value
    /// is still served is told nothing. The error is the server's log's, never sent.
    pub failing: bool,
    /// The version of the value a read is served, as the read gives it in its [`versions`](Versioned::versions), even
    /// while its reloads fail; `None` when `failing`. A hash of its content: equal contents have equal versions,
    /// whichever load kept them, and a version says nothing of order.
    pub version: Option<String>,
}

/// The version of one value a read was built from: a [`Change`]'s value and version, named as a `Change` names them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ShownVersion {
    /// The value.
    #[serde(flatten)]
    pub shown: Shown,
    /// Its version, as the stream tells it.
    pub version: String,
}

/// A read that a follow stream tells the changes of: its value, and the version of each value it was built from, as
/// [`Change::version`] tells it. A read is up to date with a value while the version it holds equals the one told.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "Versioned{T}")]
pub struct Versioned<T> {
    /// What the route reads.
    pub value: T,
    /// The version of each value it was built from, as it served it. A value it did not get in time, as the images of
    /// the projects, has the version of what it served without it; one it could not read, as the containers of the
    /// swarm while they fail, is left out.
    pub versions: Vec<ShownVersion>,
}

impl<T> Versioned<T> {
    /// The version it gives of `shown`: `None` for a value it was not built from, or could not read.
    ///
    /// ```
    /// use hangar_api::{Shown, ShownVersion, Versioned};
    ///
    /// let read = Versioned {
    ///     value: (),
    ///     versions: vec![ShownVersion { shown: Shown::Overview, version: "3fc610a21b0dcc9b".to_owned() }],
    /// };
    ///
    /// assert_eq!(read.version(&Shown::Overview), Some("3fc610a21b0dcc9b"));
    /// assert_eq!(read.version(&Shown::Swarm), None);
    /// ```
    pub fn version(&self, shown: &Shown) -> Option<&str> {
        self.versions
            .iter()
            .find(|each| each.shown == *shown)
            .map(|each| each.version.as_str())
    }
}

quoll::group! {
    /// What a page follows of what it shows.
    #[auth(crate::Session)]
    pub group Changes {
        /// The changes of what a page shows, until it closes the stream: first the state of each value, then each
        /// change. The containers, the images, the overview and the batches are told to every stream; the swarm when
        /// `swarm` is true; each card of `cards` whose key `hangar.yml` places, as a widget of its service, the others
        /// left out, and a card named twice followed once. A card and the swarm are loaded and reloaded while a page
        /// follows them, whatever their state, a card at 9/10 of its `ttl`, and never while none does.
        POST "/follow" => follow(follow: &Follow) -> Events<Change>;
    }
}
