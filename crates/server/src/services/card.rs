//! What every service's card is: one trait, [`Card`], which a module implements with how it reads its API alone, and
//! one generic mechanism, [`Cards`], which keeps its cards in quoll-cache, finds the service a declaration names, keeps
//! one client per service, logs a failed load and answers its route.

use std::fmt;
use std::future::Future;
use std::hash::Hash;
use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use hangar_api::{Shown, ShownCard, Versioned};
use hangar_core::WidgetKind;
use quoll_cache::{Cache, Policy};

use super::error::LoadError;
use super::{Declared, Reads, Service, ServicesState};
use crate::changes::{Told, card_version, shown_version, told};
use crate::failure::Failure;

/// A service's card, as one module reads it: what a card asks, what it gives, the client it reads with, and what its
/// declaration gives its load. The rest, the cache, the service and the route's answer, is [`Cards`]'s.
pub(super) trait Card: 'static {
    /// What a card asks: its parts, and their limits.
    type Read: Clone + Eq + Hash + fmt::Debug + Send + Sync + 'static;

    /// What a card gives: compared with the one before it by a follower, which is told a card that differs, and hashed
    /// for its version.
    type Data: Clone + Eq + Hash + Send + Sync + 'static;

    /// The client of the service's contract, kept per service: a clone shares its connections.
    type Client: Clone + Send + Sync + 'static;

    /// What a declaration gives a load beyond where its service is, as Finnhub's symbols or Jellyfin's user, borrowed
    /// from the declaration; `()` for a service that takes nothing more.
    type Options<'a>: Copy + Send + Sync;

    /// The service's name, as the logs write it.
    const NAME: &'static str;

    /// The card of the widget placed as `widget`, as `read` asks it, as a body of [`Follow`](hangar_api::Follow) and
    /// [`Shown::Card`] name it: its variant of [`ShownCard`], which names the service.
    fn shown(widget: String, read: Self::Read) -> ShownCard;

    /// What `found` gives a load of this service; `None` for a declaration of another service's widget, whose key the
    /// route answers 404.
    fn options<'a>(found: Declared<'a>) -> Option<Self::Options<'a>>;

    /// The client of `service`, with its key. Built by [`Cards`]'s cache of clients alone, once per service.
    ///
    /// # Errors
    ///
    /// When it cannot be built, or its key cannot be sent.
    fn client(service: &Service) -> Result<Self::Client, LoadError>;

    /// The card `read` asks, read with `client` for a declaration that gives `options`: one load, each part a call or
    /// more of the service.
    ///
    /// # Errors
    ///
    /// When a part fails: the card's cache keeps its last value.
    ///
    /// An impl writes `options` as `Self::Options<'a>`: its lifetime is bound only through the projection, here as
    /// there, or the two signatures do not match (E0195).
    fn load<'a>(
        client: &Self::Client,
        options: Self::Options<'a>,
        read: Self::Read,
    ) -> impl Future<Output = Result<Self::Data, LoadError>> + Send;
}

/// The cards of one service, `C`: kept by quoll-cache, keyed by the widget's declaration and the card's read, each fresh
/// for its declaration's `ttl`, then served stale for ever while it reloads behind its reader, 1,000 at most. And its
/// clients, one per service resolved, its address and its key: every load and image of that service calls with it, on
/// its connections.
pub(super) struct Cards<C: Card> {
    reads: Arc<Reads>,
    clients: Cache<C::Client, Service>,
    cards: Cache<C::Data, (WidgetKind, C::Read)>,
    card: PhantomData<fn() -> C>,
}

/// A card's load that failed, with the card it was of: the service, the widget's type and the read. Logged once per
/// failure: by quoll-cache, with its sources, when no reader waited for the load, as a reload behind a stale card; else
/// by the first reader that waited for it, the others sharing it.
#[derive(Debug, thiserror::Error)]
#[error("could not load a {widget} card of {service}, read {read}")]
pub(super) struct CardFailure {
    service: &'static str,
    widget: String,
    read: String,
    #[source]
    error: LoadError,
    logged: AtomicBool,
}

impl CardFailure {
    /// Logs the failure, unless a reader did already.
    fn log_once(&self) {
        if !self.logged.swap(true, Ordering::SeqCst) {
            tracing::warn!(
                error = %Failure::chain(self),
                "a widget's card did not load: the one kept, if any, is served as it was"
            );
        }
    }
}

/// What the loads of a service's cards read with: where the service is, and its clients.
type Source<C> = (Arc<Reads>, Cache<<C as Card>::Client, Service>);

impl<C: Card> Cards<C> {
    /// How long a client is kept: for ever. A changed address or key is another [`Service`], so another client.
    const CLIENT: Policy = Policy::fresh(Duration::MAX);

    /// How many clients of the service are kept at most: one per address and key a declaration resolves, the least
    /// recently read dropped past them, as one of a key changed.
    const CLIENTS: usize = 16;

    /// The cards of `C`, whose loads read with `reads`. Nothing is loaded, nor built, before a card is read.
    pub(super) fn new(reads: &Arc<Reads>) -> Self {
        let clients: Cache<C::Client, Service> = Cache::builder()
            .expire_after(Self::CLIENT)
            .max_capacity(Self::CLIENTS)
            .build(|(), service: Service| async move { C::client(&service) });
        let cards = ServicesState::cards(&(Arc::clone(reads), clients.clone())).build(
            |(reads, clients): Source<C>, (kind, read): (WidgetKind, C::Read)| async move {
                Self::load(&reads, &clients, &kind, read).await
            },
        );

        Self {
            reads: Arc::clone(reads),
            clients,
            cards,
            card: PhantomData,
        }
    }

    /// The client of `service`, built once for every load and image of it.
    ///
    /// # Errors
    ///
    /// When it cannot be built, or its key cannot be sent.
    pub(super) async fn client(&self, service: Service) -> Result<C::Client, LoadError> {
        Self::client_in(&self.clients, service).await
    }

    /// The client of `service`, as `clients` keep it.
    async fn client_in(
        clients: &Cache<C::Client, Service>,
        service: Service,
    ) -> Result<C::Client, LoadError> {
        clients.get(service).await.map_err(LoadError::Client)
    }

    /// The card of the widget placed as `key`, as `read` asks it: loaded once for every reader. A key of another
    /// service's widget is answered before the cache, and calls nothing.
    ///
    /// # Errors
    ///
    /// A 404 for a key that places no widget of `C`, a 502 when its load failed with no card kept.
    pub(super) async fn get(&self, key: &str, read: C::Read) -> quoll::Result<Versioned<C::Data>> {
        let placement = self.reads.placement(key).await?;

        if C::options(Declared::of(&placement.widget.kind)).is_none() {
            return Err(ServicesState::unknown(key));
        }

        let shown = Shown::Card(C::shown(key.to_owned(), read.clone()));
        let card = self
            .cards
            .get((placement.widget.kind.clone(), read))
            .await
            .map_err(|error| {
                let code = ServicesState::unavailable_code(&placement);

                // A load's own failure, which every reader of it shares: logged once.
                if let Some(failure) = error.downcast_ref::<CardFailure>() {
                    failure.log_once();

                    return code.into();
                }

                Failure::logged(code, &error)
            })?;

        Ok(Versioned {
            versions: vec![shown_version(shown, card_version(&card))],
            value: card,
        })
    }

    /// Follows the card of a widget of `kind` as `read` asks it, told as `shown`, which keeps it reloaded at 9/10 of its
    /// `ttl` while the stream lives: its state, then each card that differs, and its failures. `None` for a widget of
    /// another service, which the route answers 404.
    pub(super) fn follow(&self, shown: Shown, kind: WidgetKind, read: C::Read) -> Option<Told> {
        C::options(Declared::of(&kind))?;

        Some(told(shown, self.cards.changes((kind, read)), |card| {
            Some(card_version(card))
        }))
    }

    /// The card of a widget of `kind` as `read` asks it, its failure with the service, the widget's type and the read,
    /// for its one log.
    async fn load(
        reads: &Reads,
        clients: &Cache<C::Client, Service>,
        kind: &WidgetKind,
        read: C::Read,
    ) -> Result<C::Data, CardFailure> {
        Self::loaded(reads, clients, kind, read.clone())
            .await
            .map_err(|error| CardFailure {
                service: C::NAME,
                widget: kind.name().to_owned(),
                read: format!("{read:?}"),
                error,
                logged: AtomicBool::new(false),
            })
    }

    /// The card: the service the declaration names, resolved now, its kept client, and `C`'s load.
    async fn loaded(
        reads: &Reads,
        clients: &Cache<C::Client, Service>,
        kind: &WidgetKind,
        read: C::Read,
    ) -> Result<C::Data, LoadError> {
        let found = Declared::of(kind);
        let options = C::options(found)
            .ok_or_else(|| LoadError::refused(format!("not a widget of {}", C::NAME)))?;
        let client = Self::client_in(clients, reads.service(&found).await?).await?;

        C::load(&client, options, read).await
    }
}

/// Names the service, not its cards.
impl<C: Card> fmt::Debug for Cards<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cards")
            .field("service", &C::NAME)
            .finish_non_exhaustive()
    }
}
