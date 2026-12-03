//! The services the dashboard's widgets read, one route each: where a placement's service is, by the one `match` that
//! reads a declaration of `hangar.yml` into its service and its options; each card, kept by quoll-cache for its
//! declaration's `ttl`, then served stale for ever while it reloads behind its reader; the client of each service, with
//! its key; each part of a service, a call of it, kept by the call behind the cards; and the images the parts name,
//! relayed.

mod backrest;
mod beszel;
mod cache;
mod clients;
mod error;
mod finnhub;
mod forgejo;
mod frigate;
mod github;
mod gluetun;
mod images;
mod jellyfin;
mod miniflux;
mod routes;
mod tcg_collector;
mod time;

use std::collections::HashSet;
use std::error::Error as StdError;
use std::fmt;
use std::hash::Hash;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use hangar_api::{
    BackrestData, BackrestRead, BeszelData, BeszelRead, ErrorCode, FinnhubData, FinnhubRead,
    ForgejoData, ForgejoRead, FrigateData, FrigateRead, GithubData, GithubRead, GluetunData,
    GluetunRead, JellyfinData, JellyfinRead, MinifluxData, MinifluxRead, TcgCollectorData,
    TcgCollectorRead,
};
use hangar_core::{Config, FollowedCard, Runtime, ServiceOptions, Store, WidgetKind};
use http::header::{AUTHORIZATION, HeaderValue};
use quoll::Route;
use quoll::client::{self, Builder, Contract};
use quoll_cache::{Cache, CacheBuilder, Expiry, NoTags};
use reqwest::Request;
use reqwest_middleware::Middleware;
use tokio::sync::OnceCell;

use crate::Settings;
use crate::failure::Failure;
use crate::widgets::Placement;
use backrest::Backrest;
use beszel::Beszel;
use error::LoadError;
use finnhub::Finnhub;
use forgejo::Forgejo;
use frigate::Frigate;
use github::Github;
use gluetun::Gluetun;
use images::Image;
use jellyfin::Jellyfin;
use miniflux::Miniflux;
use tcg_collector::TcgCollector;
use time::Moment;

/// What the services' routes run on: the cards, one cache per service's route, each keyed by the widget's declaration
/// and the card's read, and what their loads read.
#[derive(Debug)]
pub(crate) struct ServicesState {
    reads: Arc<Reads>,
    backrest: Cache<BackrestData, (WidgetKind, BackrestRead)>,
    beszel: Cache<BeszelData, (WidgetKind, BeszelRead)>,
    finnhub: Cache<FinnhubData, (WidgetKind, FinnhubRead)>,
    forgejo: Cache<ForgejoData, (WidgetKind, ForgejoRead)>,
    frigate: Cache<FrigateData, (WidgetKind, FrigateRead)>,
    github: Cache<GithubData, (WidgetKind, GithubRead)>,
    gluetun: Cache<GluetunData, (WidgetKind, GluetunRead)>,
    jellyfin: Cache<JellyfinData, (WidgetKind, JellyfinRead)>,
    miniflux: Cache<MinifluxData, (WidgetKind, MinifluxRead)>,
    tcg_collector: Cache<TcgCollectorData, (WidgetKind, TcgCollectorRead)>,
}

/// What a card's load reads: the store, whose `hangar.yml` places the widgets and whose `.env.global` holds the
/// services' keys, the domain, the two services of the server's settings, and each service, with its clients and its
/// calls kept.
#[derive(Debug)]
struct Reads {
    store: Arc<Store<Runtime>>,
    /// The domain the apps are served under, which a service's default address is under.
    domain: Arc<str>,
    /// GitHub's public API, at the address and with the token of the server's settings.
    github_api: FixedService,
    /// Finnhub's public API, at the address and with the key of the server's settings.
    finnhub_api: FixedService,
    /// Where every declaration of `hangar.yml` said its service was, at the last read of a card: what a card's load
    /// takes, as the read that starts it read `hangar.yml` just before, and the load does not read it again.
    declared: Mutex<Arc<HashSet<ServiceKey>>>,
    backrest: Backrest,
    beszel: Beszel,
    finnhub: Finnhub,
    forgejo: Forgejo,
    frigate: Frigate,
    github: Github,
    gluetun: Gluetun,
    jellyfin: Jellyfin,
    miniflux: Miniflux,
    tcg_collector: TcgCollector,
}

/// How long a card is kept: its declaration's own policy, from its key, so that two declarations of one service keep
/// their own `ttl`.
#[derive(Debug, Clone, Copy)]
struct DeclaredTtl;

impl<V, R> Expiry<V, (WidgetKind, R)> for DeclaredTtl {
    fn policy(&self, (kind, _): &(WidgetKind, R), _: &V) -> quoll_cache::Policy {
        Declared::of(kind).policy()
    }
}

impl ServicesState {
    /// The cards a service keeps at most: the dashboard places a few dozen, and a declaration changed in `hangar.yml`
    /// leaves its old card behind until the bound evicts it.
    const CARDS: usize = 1_000;

    /// The services of the store of `settings`, read with `runtime`. Nothing is loaded before a card is read.
    pub(crate) fn new(settings: &Settings, runtime: Runtime) -> Arc<Self> {
        let reads = Arc::new(Reads {
            store: Arc::new(Store::new(
                settings.store_url.clone(),
                settings.data_dir.clone(),
                runtime,
            )),
            domain: settings.domain.as_str().into(),
            github_api: FixedService {
                name: "github",
                api: settings.github_api_url.clone(),
                key: settings
                    .github_token
                    .as_ref()
                    .map(|token| token.expose().to_owned()),
            },
            finnhub_api: FixedService {
                name: "finnhub",
                api: settings.finnhub_api_url.clone(),
                key: settings
                    .finnhub_api_key
                    .as_ref()
                    .map(|key| key.expose().to_owned()),
            },
            declared: Mutex::default(),
            backrest: Backrest::new(),
            beszel: Beszel::new(),
            finnhub: Finnhub::new(),
            forgejo: Forgejo::new(),
            frigate: Frigate::new(),
            github: Github::new(),
            gluetun: Gluetun::new(),
            jellyfin: Jellyfin::new(),
            miniflux: Miniflux::new(),
            tcg_collector: TcgCollector::new(),
        });
        let cards = Self::cards(&reads);

        Arc::new(Self {
            backrest: cards.build(|reads: Arc<Reads>, (kind, read)| async move {
                let loaded = reads.backrest(&kind, read).await;

                Reads::logged(&kind, &read, loaded)
            }),
            beszel: cards.build(|reads: Arc<Reads>, (kind, read)| async move {
                let loaded = reads.beszel(&kind, read).await;

                Reads::logged(&kind, &read, loaded)
            }),
            finnhub: cards.build(|reads: Arc<Reads>, (kind, read)| async move {
                let loaded = reads.finnhub(&kind, read).await;

                Reads::logged(&kind, &read, loaded)
            }),
            forgejo: cards.build(|reads: Arc<Reads>, (kind, read)| async move {
                let loaded = reads.forgejo(&kind, read).await;

                Reads::logged(&kind, &read, loaded)
            }),
            frigate: cards.build(|reads: Arc<Reads>, (kind, read)| async move {
                let loaded = reads.frigate(&kind, read).await;

                Reads::logged(&kind, &read, loaded)
            }),
            github: cards.build(|reads: Arc<Reads>, (kind, read)| async move {
                let loaded = reads.github(&kind, read).await;

                Reads::logged(&kind, &read, loaded)
            }),
            gluetun: cards.build(|reads: Arc<Reads>, (kind, read)| async move {
                let loaded = reads.gluetun(&kind, read).await;

                Reads::logged(&kind, &read, loaded)
            }),
            jellyfin: cards.build(|reads: Arc<Reads>, (kind, read)| async move {
                let loaded = reads.jellyfin(&kind, read).await;

                Reads::logged(&kind, &read, loaded)
            }),
            miniflux: cards.build(|reads: Arc<Reads>, (kind, read)| async move {
                let loaded = reads.miniflux(&kind, read).await;

                Reads::logged(&kind, &read, loaded)
            }),
            tcg_collector: cards.build(|reads: Arc<Reads>, (kind, read)| async move {
                let loaded = reads.tcg_collector(&kind, read).await;

                Reads::logged(&kind, &read, loaded)
            }),
            reads,
        })
    }

    /// The builder of every service's cards, whose loads take `source`: each card kept by its declaration's policy,
    /// [`CARDS`](Self::CARDS) at most per service.
    fn cards<S: Clone>(source: &S) -> CacheBuilder<S, DeclaredTtl, NoTags> {
        Cache::builder()
            .source(source)
            .expire_after(DeclaredTtl)
            .max_capacity(Self::CARDS)
    }

    /// The card of the widget placed as `key` as `read` asks it, from `cards`, whose service `is` tells: kept for its
    /// declaration's `ttl`, then served at once while it reloads behind its reader, loaded once for every reader. A key
    /// of another service's widget is answered before the cache, and calls nothing. A declaration changed in
    /// `hangar.yml` is another key, read anew; a removed one is never read again, and goes out with the capacity.
    ///
    /// # Errors
    ///
    /// A 404 for a key that places no widget of that service, a 502 when its load failed with no card kept.
    async fn card<T, R>(
        &self,
        key: &str,
        is: fn(&Declared<'_>) -> bool,
        cards: &Cache<T, (WidgetKind, R)>,
        read: R,
    ) -> quoll::Result<T>
    where
        T: Clone + Send + Sync + 'static,
        R: Clone + Eq + Hash + Send + Sync + 'static,
    {
        let placement = self.reads.card_placement(key).await?;

        if !is(&Declared::of(&placement.widget.kind)) {
            return Err(Self::unknown(key));
        }

        cards
            .get((placement.widget.kind.clone(), read))
            .await
            .map_err(|error| {
                // A load's own failure is logged by the load, which every reader of it shares.
                if error.downcast_ref::<Arc<LoadError>>().is_some() {
                    return Self::unavailable_code(&placement).into();
                }

                Failure::logged(Self::unavailable_code(&placement), &error)
            })
    }

    /// The answer to a key that places no widget of the service asked: none at all, or one of another service.
    fn unknown(key: &str) -> quoll::Error {
        ErrorCode::UnknownPlacement {
            key: key.to_owned(),
        }
        .into()
    }

    /// The answer to a read whose service did not answer, for the widget of `placement`.
    fn unavailable_code(placement: &Placement) -> ErrorCode {
        ErrorCode::WidgetUnavailable {
            widget: placement.widget.kind.name().to_owned(),
        }
    }

    /// The answer to a read whose service did not answer, logged whole, for the widget of `placement`.
    fn unavailable(placement: &Placement, error: &dyn StdError) -> quoll::Error {
        Failure::logged(Self::unavailable_code(placement), error)
    }
}

impl Reads {
    /// The widget placed as `key`, as `hangar.yml` places it now, and where every declaration of it says its service
    /// is.
    async fn placement_and_declared(
        &self,
        key: &str,
    ) -> quoll::Result<(Placement, Arc<HashSet<ServiceKey>>)> {
        let config = self.config().await?;
        let declared = self.declared(&config);

        Ok((Self::placed(config, key)?, declared))
    }

    /// `hangar.yml`, as the store has it now.
    async fn config(&self) -> quoll::Result<Config> {
        self.store
            .config()
            .await
            .map_err(|error| Failure::store(ErrorCode::ConfigUnreadable, &error))
    }

    /// The widget `config` places as `key`.
    fn placed(config: Config, key: &str) -> quoll::Result<Placement> {
        Placement::all(config.widgets)
            .into_iter()
            .find(|placement| placement.key == key)
            .ok_or_else(|| ServicesState::unknown(key))
    }

    /// Where every declaration of `config` says its service is.
    fn declared(&self, config: &Config) -> Arc<HashSet<ServiceKey>> {
        let declared = config
            .widgets
            .iter()
            .filter_map(|widget| self.origin(&Declared::of(&widget.kind)))
            .map(|origin| origin.key())
            .collect();

        Arc::new(declared)
    }

    /// Where the service `found` reads is: a store app, or one of the server's settings; `None` for a widget that
    /// reads none.
    fn origin(&self, found: &Declared<'_>) -> Option<Origin> {
        let app = |at: &ServiceAt<'_>| Origin::App {
            app: at.app,
            options: at.options.clone(),
            store: Arc::clone(&self.store),
            domain: Arc::clone(&self.domain),
        };

        match found {
            Declared::Nothing => None,
            Declared::Backrest(at)
            | Declared::Beszel(at)
            | Declared::Forgejo { at, .. }
            | Declared::Frigate(at)
            | Declared::Gluetun(at)
            | Declared::Miniflux(at)
            | Declared::Jellyfin { at, .. }
            | Declared::TcgCollector { at, .. } => Some(app(at)),
            Declared::Github { .. } => Some(Origin::Settings(self.github_api.clone())),
            Declared::Finnhub { .. } => Some(Origin::Settings(self.finnhub_api.clone())),
        }
    }

    /// The widget placed as `key`, for a read of its card, before its cache: where every declaration says its service
    /// is is kept for the load the read may start.
    async fn card_placement(&self, key: &str) -> quoll::Result<Placement> {
        let (placement, declared) = self.placement_and_declared(key).await?;

        *self.declared.lock().unwrap_or_else(PoisonError::into_inner) = declared;

        Ok(placement)
    }

    /// What finds the service `found` reads, among the services `declared`, its calls kept for its `ttl`; `None` for
    /// a widget that reads none.
    fn locator(&self, found: &Declared<'_>, declared: Arc<HashSet<ServiceKey>>) -> Option<Locator> {
        Some(Locator {
            origin: self.origin(found)?,
            fresh: found.ttl(),
            declared,
            resolved: Arc::new(OnceCell::new()),
        })
    }

    /// What finds the service of a card's load, among the services declared at the last read of a card: the load does
    /// not read `hangar.yml` again, which the read that starts it read just before.
    ///
    /// # Errors
    ///
    /// When the widget reads no service.
    fn card_locator(&self, found: &Declared<'_>) -> Result<Locator, LoadError> {
        let declared = Arc::clone(&self.declared.lock().unwrap_or_else(PoisonError::into_inner));

        self.locator(found, declared)
            .ok_or_else(|| LoadError::refused("the widget reads no service"))
    }

    /// `loaded`, the card of a widget of `kind` as `read` asks it, its failure logged with the widget's type: the load
    /// is shared by every placement of the declaration, and a reload that no reader waits for logs nothing else of the
    /// widget's.
    fn logged<T, R: fmt::Debug>(
        kind: &WidgetKind,
        read: &R,
        loaded: Result<T, Arc<LoadError>>,
    ) -> Result<T, Arc<LoadError>> {
        if let Err(error) = &loaded {
            tracing::warn!(
                widget = kind.name(),
                ?read,
                error = %Failure::chain(&**error),
                "could not load a widget's card: the one kept, if any, is served as it was"
            );
        }

        loaded
    }

    async fn backrest(
        &self,
        kind: &WidgetKind,
        read: BackrestRead,
    ) -> Result<BackrestData, Arc<LoadError>> {
        let locator = self.card_locator(&Declared::of(kind))?;

        self.backrest.read(&locator, read).await
    }

    async fn beszel(
        &self,
        kind: &WidgetKind,
        read: BeszelRead,
    ) -> Result<BeszelData, Arc<LoadError>> {
        let locator = self.card_locator(&Declared::of(kind))?;

        self.beszel.read(&locator, read).await
    }

    async fn finnhub(
        &self,
        kind: &WidgetKind,
        read: FinnhubRead,
    ) -> Result<FinnhubData, Arc<LoadError>> {
        let found = Declared::of(kind);
        let Declared::Finnhub { tickers, .. } = found else {
            return Err(Arc::new(LoadError::refused("not a Finnhub widget")));
        };
        let locator = self.card_locator(&found)?;

        self.finnhub.read(&locator, tickers, read).await
    }

    async fn forgejo(
        &self,
        kind: &WidgetKind,
        read: ForgejoRead,
    ) -> Result<ForgejoData, Arc<LoadError>> {
        let found = Declared::of(kind);
        let Declared::Forgejo { owners, .. } = found else {
            return Err(Arc::new(LoadError::refused("not a Forgejo widget")));
        };
        let locator = self.card_locator(&found)?;

        self.forgejo.read(&locator, owners, read).await
    }

    async fn frigate(
        &self,
        kind: &WidgetKind,
        read: FrigateRead,
    ) -> Result<FrigateData, Arc<LoadError>> {
        let locator = self.card_locator(&Declared::of(kind))?;

        self.frigate.read(&locator, read).await
    }

    async fn github(
        &self,
        kind: &WidgetKind,
        read: GithubRead,
    ) -> Result<GithubData, Arc<LoadError>> {
        let found = Declared::of(kind);
        let Declared::Github { repositories, .. } = found else {
            return Err(Arc::new(LoadError::refused("not a GitHub widget")));
        };
        let locator = self.card_locator(&found)?;

        self.github.read(&locator, repositories, read).await
    }

    async fn gluetun(
        &self,
        kind: &WidgetKind,
        read: GluetunRead,
    ) -> Result<GluetunData, Arc<LoadError>> {
        let locator = self.card_locator(&Declared::of(kind))?;

        self.gluetun.read(&locator, read).await
    }

    async fn jellyfin(
        &self,
        kind: &WidgetKind,
        read: JellyfinRead,
    ) -> Result<JellyfinData, Arc<LoadError>> {
        let found = Declared::of(kind);
        let Declared::Jellyfin { user, .. } = found else {
            return Err(Arc::new(LoadError::refused("not a Jellyfin widget")));
        };
        let locator = self.card_locator(&found)?;

        self.jellyfin.read(&locator, user, read).await
    }

    async fn miniflux(
        &self,
        kind: &WidgetKind,
        read: MinifluxRead,
    ) -> Result<MinifluxData, Arc<LoadError>> {
        let locator = self.card_locator(&Declared::of(kind))?;

        self.miniflux.read(&locator, read).await
    }

    async fn tcg_collector(
        &self,
        kind: &WidgetKind,
        read: TcgCollectorRead,
    ) -> Result<TcgCollectorData, Arc<LoadError>> {
        let found = Declared::of(kind);
        let Declared::TcgCollector { days, cards, .. } = found else {
            return Err(Arc::new(LoadError::refused("not a tcg-collector widget")));
        };
        let locator = self.card_locator(&found)?;

        self.tcg_collector.read(&locator, days, cards, read).await
    }
}

/// What a declaration of `hangar.yml` says of the service its widget reads: which, where, and the options it gives
/// it. One `match` reads every type of widget into it: a type added to the core is a compile error there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Declared<'a> {
    /// The clock and Docker's stats: no service is read through these routes.
    Nothing,
    /// Backrest.
    Backrest(ServiceAt<'a>),
    /// Beszel.
    Beszel(ServiceAt<'a>),
    /// Forgejo, and the owners whose repositories are read.
    Forgejo {
        /// Where it is.
        at: ServiceAt<'a>,
        /// The users and organizations; `None`, every repository the key sees.
        owners: Option<&'a [String]>,
    },
    /// Frigate.
    Frigate(ServiceAt<'a>),
    /// Gluetun.
    Gluetun(ServiceAt<'a>),
    /// Miniflux.
    Miniflux(ServiceAt<'a>),
    /// Jellyfin, and the user whose latest items are read: Jellyfin has none of the whole server.
    Jellyfin {
        /// Where it is.
        at: ServiceAt<'a>,
        /// The user.
        user: &'a str,
    },
    /// tcg-collector, and the cards followed.
    TcgCollector {
        /// Where it is.
        at: ServiceAt<'a>,
        /// How many days the price curves cover.
        days: u16,
        /// The cards.
        cards: &'a [FollowedCard],
    },
    /// GitHub's public API, at the server's own address, and the repositories read.
    Github {
        /// How long its calls stay fresh; `None`, the default.
        ttl: Option<Duration>,
        /// The repositories, `owner/repo`.
        repositories: &'a [String],
    },
    /// Finnhub's public API, at the server's own address, with the server's key, and the symbols read.
    Finnhub {
        /// How long its calls stay fresh; `None`, the default.
        ttl: Option<Duration>,
        /// The symbols.
        tickers: &'a [String],
    },
}

impl<'a> Declared<'a> {
    /// How long a card is served as it is when the declaration gives no `ttl`: the dashboard does not read it again by
    /// itself, so this is what a visit sees.
    const FRESH: Duration = Duration::from_secs(30 * 60);

    /// How long past its `ttl` a card is still served at once while it is read again: for ever, so that a card seen
    /// once never waits for its service again until the server restarts, even while its service does not answer.
    const STALE: Duration = Duration::MAX;

    /// What the declaration of a widget of `kind` says of its service.
    pub(crate) fn of(kind: &'a WidgetKind) -> Self {
        match kind {
            WidgetKind::Clock | WidgetKind::DockerGeneralStats => Self::Nothing,
            WidgetKind::BackrestSummary { service } => {
                Self::Backrest(ServiceAt::new("backrest", service))
            }
            WidgetKind::BeszelServerStats { service } => {
                Self::Beszel(ServiceAt::new("beszel", service))
            }
            WidgetKind::ForgejoCi { service, owners } => Self::Forgejo {
                at: ServiceAt::new("forgejo", service),
                owners: owners.as_deref(),
            },
            WidgetKind::FrigateEvents { service } => {
                Self::Frigate(ServiceAt::new("frigate", service))
            }
            WidgetKind::GluetunVpnStatus { service } => {
                Self::Gluetun(ServiceAt::new("gluetun", service))
            }
            WidgetKind::MinifluxEntries { service } => {
                Self::Miniflux(ServiceAt::new("miniflux", service))
            }
            WidgetKind::JellyfinLatest { service, user } => Self::Jellyfin {
                at: ServiceAt::new("jellyfin", service),
                user,
            },
            WidgetKind::TcgCollectorCards {
                service,
                days,
                cards,
            } => Self::TcgCollector {
                at: ServiceAt::new("tcg-collector", service),
                days: *days,
                cards,
            },
            WidgetKind::GithubReleases { ttl, repositories } => Self::Github {
                ttl: *ttl,
                repositories,
            },
            WidgetKind::StockPrices { ttl, tickers } => Self::Finnhub { ttl: *ttl, tickers },
        }
    }

    /// The store app it reads, and where; `None` for a widget that reads none, as the clock or GitHub's releases.
    pub(crate) fn service(&self) -> Option<&ServiceAt<'a>> {
        match self {
            Self::Backrest(at)
            | Self::Beszel(at)
            | Self::Forgejo { at, .. }
            | Self::Frigate(at)
            | Self::Gluetun(at)
            | Self::Miniflux(at)
            | Self::Jellyfin { at, .. }
            | Self::TcgCollector { at, .. } => Some(at),
            Self::Nothing | Self::Github { .. } | Self::Finnhub { .. } => None,
        }
    }

    /// How long its card is kept: fresh for its `ttl`, else 30 minutes, then stale for ever. Not warm: nothing calls
    /// its service while no page reads its card.
    pub(crate) fn policy(&self) -> quoll_cache::Policy {
        quoll_cache::Policy::fresh(self.ttl()).stale(Self::STALE)
    }

    /// Its `ttl`, else 30 minutes: how long its card is fresh, and how long the calls behind it are kept, and not past
    /// it, so that a card reloaded once its `ttl` passes calls its service again rather than take a call as old as
    /// itself. Two cards of one service share a call made within it.
    pub(crate) fn ttl(&self) -> Duration {
        let ttl = match self {
            Self::Github { ttl, .. } | Self::Finnhub { ttl, .. } => *ttl,
            Self::Nothing => None,
            Self::Backrest(at)
            | Self::Beszel(at)
            | Self::Forgejo { at, .. }
            | Self::Frigate(at)
            | Self::Gluetun(at)
            | Self::Miniflux(at)
            | Self::Jellyfin { at, .. }
            | Self::TcgCollector { at, .. } => at.options.ttl,
        };

        ttl.unwrap_or(Self::FRESH)
    }
}

/// Where a store app's service is, as one declaration gives it: its app, its `url` and `link`, and its `ttl`. Two
/// declarations that resolve to the same address share its client and its calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ServiceAt<'a> {
    /// The store app, as `jellyfin`.
    pub(crate) app: &'static str,
    /// Where the declaration says it is.
    pub(crate) options: &'a ServiceOptions,
}

impl<'a> ServiceAt<'a> {
    fn new(app: &'static str, options: &'a ServiceOptions) -> Self {
        Self { app, options }
    }
}

/// Where a service is, as the server knows it without reading the store: a store app's, by its app and the address
/// its declaration writes, `url`, else `link`, `None` for the default one under the domain; one of the server's
/// settings, by its name and address. Two declarations of one key read one service: it keys the service's client and
/// its calls.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct ServiceKey {
    app: &'static str,
    address: Option<String>,
}

/// Where a read finds its service.
#[derive(Debug, Clone)]
pub(crate) enum Origin {
    /// A store app's, where its declaration says: the store's apps give its container, so its default address, and
    /// `.env.global` its key.
    App {
        app: &'static str,
        options: ServiceOptions,
        store: Arc<Store<Runtime>>,
        domain: Arc<str>,
    },
    /// One the server's settings give, as GitHub's public API.
    Settings(FixedService),
}

impl Origin {
    /// Where the service is, read without the store.
    fn key(&self) -> ServiceKey {
        match self {
            Self::App { app, options, .. } => ServiceKey {
                app,
                address: options.url.clone().or_else(|| options.link.clone()),
            },
            Self::Settings(fixed) => ServiceKey {
                app: fixed.name,
                address: Some(fixed.api.clone()),
            },
        }
    }

    /// The service, with its key, resolved now.
    async fn resolve(&self) -> Result<Service, LoadError> {
        match self {
            Self::App {
                app,
                options,
                store,
                domain,
            } => Service::resolve(store, domain, app, options).await,
            Self::Settings(fixed) => Ok(Service {
                api: fixed.api.clone(),
                key: fixed.key.clone(),
            }),
        }
    }
}

/// A service at the address, and with the key, of the server's settings.
#[derive(Clone)]
pub(crate) struct FixedService {
    /// What it is, as `github`.
    name: &'static str,
    api: String,
    key: Option<String>,
}

/// Shows whether there is a key, never the key.
impl fmt::Debug for FixedService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FixedService")
            .field("name", &self.name)
            .field("api", &self.api)
            .field("has_key", &self.key.is_some())
            .finish()
    }
}

/// What a read takes of its service: where it is, how long its calls are kept, and the service resolved, at most once
/// for the read, by the first of its parts that loads: on a miss or past the `ttl`, never within it.
#[derive(Debug, Clone)]
pub(crate) struct Locator {
    origin: Origin,
    /// How long its calls are kept: the widget's `ttl`.
    fresh: Duration,
    /// Where every declaration of `hangar.yml` says its service is, as it was read for this read.
    declared: Arc<HashSet<ServiceKey>>,
    /// The service, once a part resolved it; shared by the clones the parts' loads take.
    resolved: Arc<OnceCell<Service>>,
}

impl Locator {
    /// Where the service is, read without the store.
    pub(crate) fn key(&self) -> ServiceKey {
        self.origin.key()
    }

    /// How long its calls are kept: the widget's `ttl`.
    pub(crate) fn fresh(&self) -> Duration {
        self.fresh
    }

    /// Whether a declaration of `hangar.yml` still names the service of `key`.
    pub(crate) fn is_declared(&self, key: &ServiceKey) -> bool {
        self.declared.contains(key)
    }

    /// The service, with its key: resolved by the first call of the read, then the same for the others. A failure is
    /// not kept: the next part tries again.
    ///
    /// # Errors
    ///
    /// When the store's apps or `.env.global` cannot be read.
    pub(crate) async fn service(&self) -> Result<Service, LoadError> {
        self.resolved
            .get_or_try_init(|| self.origin.resolve())
            .await
            .cloned()
    }
}

/// The service a widget reads, resolved: where the server calls it, and its key.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Service {
    /// Where the server calls it: a store app's `url`, else its link, `link` or `https://<container>.<DOMAIN>`.
    pub(crate) api: String,
    /// Its key, `<CONTAINER>_API_KEY` of `.env.global`; `None` when it takes none, and then none is sent.
    pub(crate) key: Option<String>,
}

impl Service {
    /// The variable of `.env.global` a service's key is in, after its container's prefix.
    const KEY_SUFFIX: &str = "API_KEY";

    /// How long a call to a service may take, whatever it is: one that hangs fails its card rather than hold it.
    const DEADLINE: Duration = Duration::from_secs(10);

    /// How many times a call is tried again: once, which gets past a dropped connection without holding the card
    /// behind a dead service.
    const RETRIES: u32 = 1;

    /// What the server calls the services as.
    const USER_AGENT: &str = concat!("hangar/", env!("CARGO_PKG_VERSION"));

    /// The builder of every widget's client: tried again once, given 10 seconds.
    pub(crate) fn builder() -> Builder {
        client::builder()
            .with(client::user_agent(Self::USER_AGENT))
            .with(client::retry(Self::RETRIES))
            .with(client::timeout(Self::DEADLINE))
    }

    /// The client of the contract `A` at this service's address, with `credential`, which sends its key, when it has
    /// one; `name` names the service in the error.
    ///
    /// # Errors
    ///
    /// When the client cannot be built, as when the system's TLS settings do not load.
    pub(crate) fn client<A: Contract>(
        &self,
        name: &str,
        credential: Option<impl Middleware>,
    ) -> Result<A::Client, LoadError> {
        let builder = match credential {
            Some(credential) => Self::builder().with(credential),
            None => Self::builder(),
        };

        self.build::<A>(builder, name)
    }

    /// The credential that sends `value` as the `Authorization` of each call of a client, for a service whose key goes
    /// there in a form of its own: Beszel's raw token, Jellyfin's `MediaBrowser Token="..."`. quoll's header schemes
    /// leave `Authorization` to its `Bearer` and `Basic`, and send a key as it is: until a scheme of the client can say
    /// where and in which form its value goes, apart from the server's schemes (quoll#147), the header is written here.
    /// The value is marked sensitive, as quoll marks a key's.
    ///
    /// # Errors
    ///
    /// When `value` cannot be a header's, as one with a line break; it is not named.
    pub(crate) fn authorization(value: &str, name: &str) -> Result<impl Middleware, LoadError> {
        let mut header = HeaderValue::from_str(value).map_err(|_| {
            LoadError::refused(format!("the key of {name} cannot be sent in a header"))
        })?;

        header.set_sensitive(true);

        Ok(client::on_request(
            move |request: &mut Request, _: &Route| {
                request.headers_mut().insert(AUTHORIZATION, header.clone());
            },
        ))
    }

    /// The client of the contract `A` at this service's address, for a service that takes no key.
    ///
    /// # Errors
    ///
    /// When the client cannot be built.
    pub(crate) fn keyless_client<A: Contract>(&self, name: &str) -> Result<A::Client, LoadError> {
        self.build::<A>(Self::builder(), name)
    }

    fn build<A: Contract>(&self, builder: Builder, name: &str) -> Result<A::Client, LoadError> {
        builder
            .build::<A>(&self.api)
            .map_err(LoadError::call(format!("build the client of {name}")))
    }

    /// Where the browser opens the service of `container`: `link`, else [`app_url`](Self::app_url).
    pub(crate) fn link(container: &str, domain: &str, options: &ServiceOptions) -> String {
        options
            .link
            .clone()
            .unwrap_or_else(|| Self::app_url(container, domain))
    }

    /// Where the reverse proxy serves `container`: `https://<container>.<domain>`.
    pub(crate) fn app_url(container: &str, domain: &str) -> String {
        format!("https://{container}.{domain}")
    }

    /// The container `app` runs as, from the store's apps: `app` itself when the store has none of that id.
    pub(crate) async fn container(store: &Store<Runtime>, app: &str) -> Result<String, LoadError> {
        let apps = store.apps().await.map_err(|source| LoadError::Store {
            what: "apps",
            source,
        })?;

        Ok(apps
            .into_iter()
            .find(|candidate| candidate.id == app)
            .map_or_else(|| app.to_owned(), |found| found.container_name))
    }

    /// The service of `app` that `options` point at, with its key, read from `.env.global` now.
    pub(crate) async fn resolve(
        store: &Store<Runtime>,
        domain: &str,
        app: &str,
        options: &ServiceOptions,
    ) -> Result<Self, LoadError> {
        let container = Self::container(store, app).await?;
        let key = store
            .env()
            .app_variable(&container, Self::KEY_SUFFIX)
            .await
            .map_err(|source| LoadError::Store {
                what: "global environment",
                source,
            })?;
        let api = options
            .url
            .clone()
            .unwrap_or_else(|| Self::link(&container, domain, options));

        Ok(Self { api, key })
    }

    /// The key, for a route that sends it in a header of its own when there is one.
    pub(crate) fn key(&self) -> Option<&str> {
        self.key.as_deref()
    }
}

/// Shows whether there is a key, never the key.
impl fmt::Debug for Service {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Service")
            .field("api", &self.api)
            .field("has_key", &self.key.is_some())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use hangar_core::{Config, DataDir, Runtime, Store, WidgetKind};
    use quoll_cache::{Cache, Policy};
    use tokio::sync::OnceCell;

    use super::{
        Backrest, Beszel, Declared, Finnhub, FixedService, Forgejo, Frigate, Github, Gluetun,
        Jellyfin, Locator, Miniflux, Origin, Reads, ServiceAt, ServiceKey, ServicesState,
        TcgCollector,
    };

    fn config(widgets: &str) -> Config {
        Config::parse(&format!("categories: []\nwidgets:\n{widgets}"))
            .expect("the configuration is valid")
    }

    #[test]
    fn keeps_a_card_for_the_ttl_of_its_declaration_or_30_minutes_then_stale_for_ever() {
        let config = config(
            "  - { type: miniflux-entries, column: 1, ttl: 5 }\n  - { type: github-releases, column: 1, \
             repositories: [a/b] }\n  - { type: stock-prices, column: 1, ttl: 600, tickers: [AAPL] }\n",
        );
        let declared: Vec<_> = config
            .widgets
            .iter()
            .map(|widget| Declared::of(&widget.kind))
            .collect();
        let card = |secs| Policy::fresh(Duration::from_secs(secs)).stale(Duration::MAX);
        let ttl = Duration::from_secs;

        assert_eq!(
            declared.iter().map(Declared::policy).collect::<Vec<_>>(),
            [card(5), card(30 * 60), card(600)]
        );
        assert_eq!(
            declared.iter().map(Declared::ttl).collect::<Vec<_>>(),
            [ttl(5), ttl(30 * 60), ttl(600)],
            "the calls behind a card are kept for its ttl alone"
        );
    }

    /// A service that counts its loads, each giving its number, or failing while `fails` says.
    #[derive(Debug, Default)]
    struct Counted {
        loads: AtomicUsize,
        fails: AtomicBool,
    }

    impl Counted {
        fn loads(&self) -> usize {
            self.loads.load(Ordering::SeqCst)
        }
    }

    /// Cards kept as the services' are, by the same builder, each loaded from `counted`.
    fn cards(counted: &Arc<Counted>) -> Cache<usize, (WidgetKind, ())> {
        ServicesState::cards(counted).build(|counted: Arc<Counted>, _| async move {
            let load = counted.loads.fetch_add(1, Ordering::SeqCst) + 1;

            if counted.fails.load(Ordering::SeqCst) {
                return Err("the service is gone".to_owned());
            }

            Ok(load)
        })
    }

    /// The widget `hangar.yml` declares as `widget`, the line of its `widgets:`.
    fn kind(widget: &str) -> WidgetKind {
        config(&format!("  - {widget}\n")).widgets[0].kind.clone()
    }

    /// A Miniflux card whose `ttl` is a minute.
    fn minute() -> (WidgetKind, ()) {
        (kind("{ type: miniflux-entries, column: 1, ttl: 60 }"), ())
    }

    async fn read(cards: &Cache<usize, (WidgetKind, ())>, card: &(WidgetKind, ())) -> usize {
        cards.get(card.clone()).await.expect("a card")
    }

    /// Lets the loads that run in the background end, time paused.
    async fn settle() {
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn reads_a_card_once_within_its_ttl() {
        let counted = Arc::new(Counted::default());
        let cards = cards(&counted);

        assert_eq!(read(&cards, &minute()).await, 1);
        tokio::time::advance(Duration::from_secs(59)).await;
        assert_eq!(read(&cards, &minute()).await, 1);
        settle().await;
        assert_eq!(counted.loads(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn serves_a_card_past_its_ttl_at_once_and_reloads_it_once_behind_its_reader() {
        let counted = Arc::new(Counted::default());
        let cards = cards(&counted);

        read(&cards, &minute()).await;
        tokio::time::advance(Duration::from_secs(61)).await;

        assert_eq!(read(&cards, &minute()).await, 1, "the stale card, at once");
        assert_eq!(read(&cards, &minute()).await, 1, "the reload runs");
        settle().await;
        assert_eq!(read(&cards, &minute()).await, 2, "the reloaded card");
        assert_eq!(counted.loads(), 2, "one reload for both stale reads");
    }

    #[tokio::test(start_paused = true)]
    async fn serves_a_card_read_30_days_past_its_ttl_at_once() {
        let counted = Arc::new(Counted::default());
        let cards = cards(&counted);

        read(&cards, &minute()).await;
        tokio::time::advance(Duration::from_secs(30 * 24 * 60 * 60)).await;

        assert_eq!(read(&cards, &minute()).await, 1);
        settle().await;
        assert_eq!(read(&cards, &minute()).await, 2);
    }

    #[tokio::test(start_paused = true)]
    async fn keeps_each_declaration_for_its_own_ttl() {
        let counted = Arc::new(Counted::default());
        let cards = cards(&counted);
        let half_hour = (kind("{ type: miniflux-entries, column: 1 }"), ());

        assert_eq!(read(&cards, &minute()).await, 1);
        assert_eq!(read(&cards, &half_hour).await, 2);
        tokio::time::advance(Duration::from_secs(61)).await;
        read(&cards, &minute()).await;
        read(&cards, &half_hour).await;
        settle().await;

        assert_eq!(
            read(&cards, &minute()).await,
            3,
            "past its minute, reloaded"
        );
        assert_eq!(read(&cards, &half_hour).await, 2, "within its 30 minutes");
        assert_eq!(counted.loads(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn loads_nothing_over_a_day_while_nobody_reads() {
        let counted = Arc::new(Counted::default());
        let cards = cards(&counted);

        read(&cards, &minute()).await;

        for _ in 0..24 * 60 {
            tokio::time::advance(Duration::from_secs(60)).await;
        }

        settle().await;
        assert_eq!(counted.loads(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn keeps_a_card_through_a_failed_reload_and_reloads_it_no_sooner_than_2_seconds_after() {
        let counted = Arc::new(Counted::default());
        let cards = cards(&counted);

        read(&cards, &minute()).await;
        counted.fails.store(true, Ordering::SeqCst);
        tokio::time::advance(Duration::from_secs(61)).await;
        read(&cards, &minute()).await;
        settle().await;

        assert_eq!(counted.loads(), 2, "the reload failed");
        tokio::time::advance(Duration::from_millis(1_900)).await;
        assert_eq!(read(&cards, &minute()).await, 1, "kept through the failure");
        settle().await;
        assert_eq!(counted.loads(), 2, "no reload within 2 s of the failure");

        tokio::time::advance(Duration::from_millis(200)).await;
        counted.fails.store(false, Ordering::SeqCst);
        assert_eq!(read(&cards, &minute()).await, 1);
        settle().await;
        assert_eq!(
            read(&cards, &minute()).await,
            3,
            "reloaded once the wait is over"
        );
    }

    #[test]
    fn reads_a_declaration_into_its_service_and_what_it_gives_it() {
        let config = config(
            "  - { type: clock, column: 1 }\n  - { type: jellyfin-latest, column: 2, user: ana, url: \
             'http://jellyfin:8096' }\n",
        );
        let declared: Vec<_> = config
            .widgets
            .iter()
            .map(|widget| Declared::of(&widget.kind))
            .collect();

        assert_eq!(declared[0], Declared::Nothing);

        let Declared::Jellyfin { at, user } = declared[1] else {
            panic!("a Jellyfin: {:?}", declared[1]);
        };

        assert_eq!((at.app, user), ("jellyfin", "ana"));
        assert_eq!(at.options.url.as_deref(), Some("http://jellyfin:8096"));
        assert_eq!(declared[1].service(), Some(&at));
        assert_eq!(declared[0].service(), None::<&ServiceAt<'_>>);
    }

    /// A store in a directory of its own, with no app: its apps' containers are their ids.
    pub(super) fn store(dir: &tempfile::TempDir) -> Arc<Store<Runtime>> {
        let data_dir = DataDir::new(dir.path()).expect("a data directory");

        Arc::new(Store::new(
            "https://example.com/store.git",
            data_dir,
            Runtime::new(),
        ))
    }

    /// What the cards of `store` read, under `example.com`, with no key for GitHub or Finnhub.
    pub(super) fn reads(store: &Arc<Store<Runtime>>) -> Reads {
        let fixed = |name| FixedService {
            name,
            api: format!("https://{name}.example.com"),
            key: None,
        };

        Reads {
            store: Arc::clone(store),
            domain: "example.com".into(),
            github_api: fixed("github"),
            finnhub_api: fixed("finnhub"),
            declared: Mutex::default(),
            backrest: Backrest::new(),
            beszel: Beszel::new(),
            finnhub: Finnhub::new(),
            forgejo: Forgejo::new(),
            frigate: Frigate::new(),
            github: Github::new(),
            gluetun: Gluetun::new(),
            jellyfin: Jellyfin::new(),
            miniflux: Miniflux::new(),
            tcg_collector: TcgCollector::new(),
        }
    }

    fn app(options: &str, store: &Arc<Store<Runtime>>) -> Origin {
        let config = config(&format!(
            "  - {{ type: jellyfin-latest, column: 1, user: ana{options} }}\n"
        ));
        let Declared::Jellyfin { at, .. } = Declared::of(&config.widgets[0].kind) else {
            panic!("a Jellyfin");
        };

        Origin::App {
            app: at.app,
            options: at.options.clone(),
            store: Arc::clone(store),
            domain: "example.com".into(),
        }
    }

    fn locator(origin: Origin) -> Locator {
        Locator {
            origin,
            fresh: Declared::Nothing.ttl(),
            declared: Arc::new(HashSet::new()),
            resolved: Arc::new(OnceCell::new()),
        }
    }

    /// A read of GitHub's API at `api`, with a token, as a declaration of `hangar.yml` names it.
    pub(super) fn fixed_locator(api: &str) -> Locator {
        let origin = Origin::Settings(FixedService {
            name: "github",
            api: api.to_owned(),
            key: Some("token".to_owned()),
        });

        Locator {
            declared: Arc::new(HashSet::from([origin.key()])),
            ..locator(origin)
        }
    }

    #[test]
    fn keys_a_store_app_s_service_by_its_url_else_its_link_and_one_of_the_settings_by_its_address()
    {
        let dir = tempfile::tempdir().expect("a directory");
        let store = store(&dir);
        let address = |options: &str| app(options, &store).key().address;
        let fixed = Origin::Settings(FixedService {
            name: "github",
            api: "https://api.github.com".to_owned(),
            key: None,
        });

        assert_eq!(
            address(", url: 'http://u', link: 'https://l'").as_deref(),
            Some("http://u")
        );
        assert_eq!(address(", link: 'https://l'").as_deref(), Some("https://l"));
        assert_eq!(address(""), None);
        assert_eq!(
            fixed.key(),
            ServiceKey {
                app: "github",
                address: Some("https://api.github.com".to_owned()),
            }
        );
    }

    #[tokio::test]
    async fn resolves_a_service_of_the_settings_as_they_give_it() {
        let fixed = locator(Origin::Settings(FixedService {
            name: "finnhub",
            api: "https://finnhub.io".to_owned(),
            key: Some("key".to_owned()),
        }));
        let service = fixed.service().await.expect("resolved");

        assert_eq!(service.api, "https://finnhub.io");
        assert_eq!(service.key(), Some("key"));
    }

    #[tokio::test]
    async fn resolves_a_store_app_s_service_once_per_read() {
        let dir = tempfile::tempdir().expect("a directory");
        let store = store(&dir);
        let read = locator(app("", &store));
        let first = read.service().await.expect("resolved");

        // `.env.global` can no longer be read: a read that resolves the service now fails.
        std::fs::create_dir(dir.path().join(".env.global")).expect("created");

        assert_eq!(first.api, "https://jellyfin.example.com");
        assert_eq!(
            read.clone().service().await.expect("the same").api,
            first.api,
            "the read's other parts take the service it resolved"
        );
        assert!(locator(app("", &store)).service().await.is_err());
    }
}
