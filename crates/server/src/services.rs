//! The services the dashboard's widgets read, one route each: where a placement's service is, by the one `match` that
//! reads a declaration of `hangar.yml` into its service and its options; each service's cards, a [`Card`](card::Card)
//! read in one load by [`Cards`], kept by quoll-cache for its declaration's `ttl`, then served stale for ever while it
//! reloads behind its reader; and the images the parts name, relayed.

mod backrest;
mod beszel;
mod card;
mod error;
mod fan_out;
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
use std::sync::Arc;
use std::time::Duration;

use hangar_api::{ErrorCode, Shown, ShownCard};
use hangar_core::{Config, FollowedCard, GlobalEnv, ServiceOptions, StoreApp, WidgetKind};
use http::header::{AUTHORIZATION, HeaderValue};
use quoll::Route;
use quoll::client::{self, Builder, Contract};
use quoll_cache::{Cache, CacheBuilder, Expiry, NoTags};
use reqwest::Request;
use reqwest_middleware::Middleware;

use crate::Settings;
use crate::changes::Told;
use crate::failure::Failure;
use crate::store_files::StoreFiles;
use crate::widgets::Placement;
use backrest::Backrest;
use beszel::Beszel;
use card::Cards;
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
    backrest: Cards<Backrest>,
    beszel: Cards<Beszel>,
    finnhub: Cards<Finnhub>,
    forgejo: Cards<Forgejo>,
    frigate: Cards<Frigate>,
    github: Cards<Github>,
    gluetun: Cards<Gluetun>,
    jellyfin: Cards<Jellyfin>,
    miniflux: Cards<Miniflux>,
    tcg_collector: Cards<TcgCollector>,
}

/// What a card's load reads: the store's files, kept, whose `hangar.yml` places the widgets, whose apps name the
/// services' containers and whose `.env.global` holds the
/// services' keys, the domain, and the two services of the server's settings.
#[derive(Debug)]
struct Reads {
    files: StoreFiles,
    /// The domain the apps are served under, which a service's default address is under.
    domain: Arc<str>,
    /// GitHub's public API, at the address and with the token of the server's settings.
    github_api: FixedService,
    /// Finnhub's public API, at the address and with the key of the server's settings.
    finnhub_api: FixedService,
}

/// How long a card is kept: its declaration's own policy, from its key, so that two declarations of one service keep
/// their own `ttl`. A failed load with no card kept waits by it too.
#[derive(Debug, Clone, Copy)]
struct DeclaredTtl;

impl<V, R> Expiry<V, (WidgetKind, R)> for DeclaredTtl {
    fn policy(&self, (kind, _): &(WidgetKind, R), _: Option<&V>) -> quoll_cache::Policy {
        Declared::of(kind).policy()
    }
}

impl ServicesState {
    /// The cards a service keeps at most: the dashboard places a few dozen, and a declaration changed in `hangar.yml`
    /// leaves its old card behind until the bound evicts it.
    const CARDS: usize = 1_000;

    /// The services of the store whose files are `files`, and of `settings`. Nothing is loaded before a card is read.
    pub(crate) fn new(settings: &Settings, files: StoreFiles) -> Arc<Self> {
        let reads = Arc::new(Reads {
            files,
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
        });

        Arc::new(Self {
            backrest: Cards::new(&reads),
            beszel: Cards::new(&reads),
            finnhub: Cards::new(&reads),
            forgejo: Cards::new(&reads),
            frigate: Cards::new(&reads),
            github: Cards::new(&reads),
            gluetun: Cards::new(&reads),
            jellyfin: Cards::new(&reads),
            miniflux: Cards::new(&reads),
            tcg_collector: Cards::new(&reads),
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

    /// Follows the `cards` a page shows, each placed as `hangar.yml` places it now, read once from the one copy the
    /// placements are listed from, that of the apps' value: a card whose key it does not place, or places as a widget
    /// of another service, is left out, and so is every card while the apps cannot be read. A card named twice is
    /// followed once. Each card is loaded while its stream lives, whatever its state, and reloaded at 9/10 of its
    /// `ttl`.
    pub(crate) async fn follow(&self, cards: Vec<ShownCard>) -> Vec<Told> {
        // No card, nothing to place: the apps are not read, and their failure is not logged at each stream.
        if cards.is_empty() {
            return Vec::new();
        }

        let apps = match self.reads.files.apps().await {
            Ok(apps) => apps,
            Err(error) => {
                tracing::warn!(
                    error = %Failure::chain(&error),
                    "the store's apps could not be read: a page's follow stream tells none of its cards"
                );

                return Vec::new();
            }
        };
        let placements = Placement::all(apps.config.widgets.clone());
        // A card named twice is one key: followed once, told once.
        let cards: HashSet<ShownCard> = cards.into_iter().collect();

        cards
            .into_iter()
            .filter_map(|card| {
                let kind = placements
                    .iter()
                    .find(|placement| placement.key == card.widget())?
                    .widget
                    .kind
                    .clone();
                let shown = Shown::Card(card.clone());

                match card {
                    ShownCard::Backrest { read, .. } => self.backrest.follow(shown, kind, read),
                    ShownCard::Beszel { read, .. } => self.beszel.follow(shown, kind, read),
                    ShownCard::Finnhub { read, .. } => self.finnhub.follow(shown, kind, read),
                    ShownCard::Forgejo { read, .. } => self.forgejo.follow(shown, kind, read),
                    ShownCard::Frigate { read, .. } => self.frigate.follow(shown, kind, read),
                    ShownCard::Github { read, .. } => self.github.follow(shown, kind, read),
                    ShownCard::Gluetun { read, .. } => self.gluetun.follow(shown, kind, read),
                    ShownCard::Jellyfin { read, .. } => self.jellyfin.follow(shown, kind, read),
                    ShownCard::Miniflux { read, .. } => self.miniflux.follow(shown, kind, read),
                    ShownCard::TcgCollector { read, .. } => {
                        self.tcg_collector.follow(shown, kind, read)
                    }
                }
            })
            .collect()
    }

    /// The answer to a read whose service did not answer, logged whole, for the widget of `placement`.
    fn unavailable(placement: &Placement, error: &dyn StdError) -> quoll::Error {
        Failure::logged(Self::unavailable_code(placement), error)
    }
}

impl Reads {
    /// The widget placed as `key`, as `hangar.yml` places it now: read once for a card, before its cache, from the one
    /// copy of `hangar.yml` the placements are listed from, that of the apps' value.
    async fn placement(&self, key: &str) -> quoll::Result<Placement> {
        let apps = self
            .files
            .apps()
            .await
            .map_err(|error| StoreFiles::failure(ErrorCode::AppsUnreadable, &error))?;

        Self::placed(Arc::clone(&apps.config), key)
    }

    /// The widget `config` places as `key`.
    fn placed(config: Arc<Config>, key: &str) -> quoll::Result<Placement> {
        Placement::all(config.widgets.clone())
            .into_iter()
            .find(|placement| placement.key == key)
            .ok_or_else(|| ServicesState::unknown(key))
    }

    /// Where the service `found` reads is: a store app, or one of the server's settings; `None` for a widget that
    /// reads none.
    fn origin(&self, found: &Declared<'_>) -> Option<Origin> {
        let app = |at: &ServiceAt<'_>| Origin::App {
            app: at.app,
            options: at.options.clone(),
            files: self.files.clone(),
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

    /// The service `found` reads, with its key, resolved now.
    ///
    /// # Errors
    ///
    /// When the widget reads no service, or the store's apps or `.env.global` cannot be read.
    async fn service(&self, found: &Declared<'_>) -> Result<Service, LoadError> {
        self.origin(found)
            .ok_or_else(|| LoadError::refused("the widget reads no service"))?
            .resolve()
            .await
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

    /// Its `ttl`, else 30 minutes: how long its card is fresh.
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

/// Where a store app's service is, as one declaration gives it: its app, its `url` and `link`, and its `ttl`.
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

/// Where a read finds its service.
#[derive(Debug, Clone)]
pub(crate) enum Origin {
    /// A store app's, where its declaration says: the store's apps give its container, so its default address, and
    /// `.env.global` its key.
    App {
        app: &'static str,
        options: ServiceOptions,
        files: StoreFiles,
        domain: Arc<str>,
    },
    /// One the server's settings give, as GitHub's public API.
    Settings(FixedService),
}

impl Origin {
    /// The service, with its key, resolved now.
    async fn resolve(&self) -> Result<Service, LoadError> {
        match self {
            Self::App {
                app,
                options,
                files,
                domain,
            } => Service::resolve(files, domain, app, options).await,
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

/// The service a widget reads, resolved: where the server calls it, and its key. The key of its kept client: a changed
/// address or key is another service, with a client of its own.
#[derive(Clone, PartialEq, Eq, Hash)]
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

    /// The container `app` runs as, among the store's `apps`: `app` itself when the store has none of that id.
    pub(crate) fn container(apps: &[StoreApp], app: &str) -> String {
        apps.iter()
            .find(|candidate| candidate.id == app)
            .map_or_else(|| app.to_owned(), |found| found.container_name.clone())
    }

    /// The service of `app` that `options` point at, with its key, from the store's apps and `.env.global` as `files`
    /// keep them: read once, then again once they change, not at each load.
    pub(crate) async fn resolve(
        files: &StoreFiles,
        domain: &str,
        app: &str,
        options: &ServiceOptions,
    ) -> Result<Self, LoadError> {
        let (apps, variables) = tokio::try_join!(
            async {
                files.apps().await.map_err(|source| LoadError::Store {
                    what: "apps",
                    source,
                })
            },
            async {
                files.env().await.map_err(|source| LoadError::Store {
                    what: "global environment",
                    source,
                })
            },
        )?;
        let container = Self::container(&apps.all, app);
        let key = GlobalEnv::app_variable_in(&variables, &container, Self::KEY_SUFFIX);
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
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Duration;

    use hangar_core::{Config, DataDir, Runtime, Store, WidgetKind};

    use crate::store_files::StoreFiles;
    use quoll_cache::{Cache, Policy};

    use super::{Declared, FixedService, Origin, ServiceAt, ServicesState};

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

    #[tokio::test]
    async fn finds_a_card_s_widget_in_the_hangar_yml_its_placements_are_listed_from() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let file = dir.path().join("app-store/config/hangar.yml");
        let write = |widget: &str| {
            std::fs::write(&file, format!("categories: []\nwidgets:\n  - {widget}\n"))
                .expect("written");
        };

        std::fs::create_dir_all(file.parent().expect("a folder")).expect("created");
        write("{ type: miniflux-entries, column: 1 }");

        // Not watched, as on a mount that sends no event: each value is kept until a change.
        let files = StoreFiles::unwatched(Store::new(
            String::new(),
            DataDir::new(dir.path()).expect("a data directory"),
            Runtime::new(),
        ));
        let reads = super::Reads {
            files: files.clone(),
            domain: "example.com".into(),
            github_api: FixedService {
                name: "github",
                api: "https://api.github.com".to_owned(),
                key: None,
            },
            finnhub_api: FixedService {
                name: "finnhub",
                api: "https://finnhub.io".to_owned(),
                key: None,
            },
        };

        files.apps().await.expect("read");
        write("{ type: github-releases, column: 1, repositories: [a/b] }");
        // `app-installed/` a link to itself, which cannot be listed: the apps' reload fails, and they keep the
        // `hangar.yml` they were read from, while its own value reloads.
        std::os::unix::fs::symlink("app-installed", dir.path().join("app-installed"))
            .expect("linked");
        files.changed().await;

        let listed = files.apps().await.expect("read");
        let kept = |config: &hangar_core::Config| format!("{:?}", config.widgets);

        assert_ne!(
            kept(&listed.config),
            kept(&files.config().await.expect("read")),
            "two copies of hangar.yml"
        );

        for placement in super::Placement::all(listed.config.widgets.clone()) {
            assert!(
                reads.placement(&placement.key).await.is_ok(),
                "a widget listed is the one its card finds"
            );
        }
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

    /// The files of a store in a directory of its own, with no app: its apps' containers are their ids.
    fn files(dir: &tempfile::TempDir) -> StoreFiles {
        let data_dir = DataDir::new(dir.path()).expect("a data directory");

        StoreFiles::new(Store::new(
            "https://example.com/store.git",
            data_dir,
            Runtime::new(),
        ))
    }

    fn app(options: &str, files: &StoreFiles) -> Origin {
        let config = config(&format!(
            "  - {{ type: jellyfin-latest, column: 1, user: ana{options} }}\n"
        ));
        let Declared::Jellyfin { at, .. } = Declared::of(&config.widgets[0].kind) else {
            panic!("a Jellyfin");
        };

        Origin::App {
            app: at.app,
            options: at.options.clone(),
            files: files.clone(),
            domain: "example.com".into(),
        }
    }

    #[tokio::test]
    async fn resolves_a_service_of_the_settings_as_they_give_it() {
        let fixed = Origin::Settings(FixedService {
            name: "finnhub",
            api: "https://finnhub.io".to_owned(),
            key: Some("key".to_owned()),
        });
        let service = fixed.resolve().await.expect("resolved");

        assert_eq!(service.api, "https://finnhub.io");
        assert_eq!(service.key(), Some("key"));
    }

    #[tokio::test]
    async fn resolves_a_store_app_s_key_from_env_global_as_it_changes() {
        let dir = tempfile::tempdir().expect("a directory");
        let files = files(&dir);
        let env = dir.path().join(".env.global");
        let key = || async { app("", &files).resolve().await.expect("resolved").key };

        std::fs::write(&env, "JELLYFIN_API_KEY=first\n").expect("written");

        assert_eq!(key().await.as_deref(), Some("first"));

        // Written by hand: the watcher sees it.
        std::fs::write(&env, "JELLYFIN_API_KEY=second\n").expect("written");

        crate::store_files::tests::seen("the key written by hand", || async {
            key().await.as_deref() == Some("second")
        })
        .await;

        std::fs::write(&env, "JELLYFIN_API_KEY=third\n").expect("written");
        // Hangar's own write is read at once.
        files.changed().await;

        assert_eq!(key().await.as_deref(), Some("third"));
        assert_eq!(
            app("", &files).resolve().await.expect("resolved").api,
            "https://jellyfin.example.com"
        );
    }
}
