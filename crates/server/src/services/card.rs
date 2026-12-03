//! What every service's card is: one trait, [`Card`], which a module implements with how it reads its API alone, and
//! one generic mechanism, [`Cards`], which keeps its cards in quoll-cache, finds the service a declaration names, builds
//! its client, logs a failed load and answers its route.

use std::fmt;
use std::future::Future;
use std::hash::Hash;
use std::marker::PhantomData;
use std::sync::Arc;

use hangar_core::WidgetKind;
use quoll_cache::Cache;

use super::error::LoadError;
use super::{Declared, Reads, Service, ServicesState};
use crate::failure::Failure;

/// A service's card, as one module reads it: what a card asks, what it gives, the client it reads with, and what its
/// declaration gives its load. The rest, the cache, the service and the route's answer, is [`Cards`]'s.
pub(super) trait Card: 'static {
    /// What a card asks: its parts, and their limits.
    type Read: Clone + Eq + Hash + fmt::Debug + Send + Sync + 'static;

    /// What a card gives.
    type Data: Clone + Send + Sync + 'static;

    /// The client of the service's contract.
    type Client: Send + Sync;

    /// What a declaration gives a load beyond where its service is, as Finnhub's symbols or Jellyfin's user, borrowed
    /// from the declaration; `()` for a service that takes nothing more.
    type Options<'a>: Copy + Send + Sync;

    /// The service's name, as the logs write it.
    const NAME: &'static str;

    /// What `found` gives a load of this service; `None` for a declaration of another service's widget, whose key the
    /// route answers 404.
    fn options<'a>(found: Declared<'a>) -> Option<Self::Options<'a>>;

    /// The client of `service`, with its key.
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
/// for its declaration's `ttl`, then served stale for ever while it reloads behind its reader, 1,000 at most.
pub(super) struct Cards<C: Card> {
    reads: Arc<Reads>,
    cards: Cache<C::Data, (WidgetKind, C::Read)>,
    card: PhantomData<fn() -> C>,
}

impl<C: Card> Cards<C> {
    /// The cards of `C`, whose loads read with `reads`. Nothing is loaded before a card is read.
    pub(super) fn new(reads: &Arc<Reads>) -> Self {
        let cards = ServicesState::cards(reads).build(
            |reads: Arc<Reads>, (kind, read): (WidgetKind, C::Read)| async move {
                Self::load(&reads, &kind, read).await.map_err(Arc::new)
            },
        );

        Self {
            reads: Arc::clone(reads),
            cards,
            card: PhantomData,
        }
    }

    /// The card of the widget placed as `key`, as `read` asks it: loaded once for every reader. A key of another
    /// service's widget is answered before the cache, and calls nothing.
    ///
    /// # Errors
    ///
    /// A 404 for a key that places no widget of `C`, a 502 when its load failed with no card kept.
    pub(super) async fn get(&self, key: &str, read: C::Read) -> quoll::Result<C::Data> {
        let placement = self.reads.placement(key).await?;

        if C::options(Declared::of(&placement.widget.kind)).is_none() {
            return Err(ServicesState::unknown(key));
        }

        self.cards
            .get((placement.widget.kind.clone(), read))
            .await
            .map_err(|error| {
                let code = ServicesState::unavailable_code(&placement);

                // A load's own failure is logged by the load, which every reader of it shares.
                if error.downcast_ref::<Arc<LoadError>>().is_some() {
                    return code.into();
                }

                Failure::logged(code, &error)
            })
    }

    /// The card of a widget of `kind` as `read` asks it, its failure logged with the service, the widget's type and
    /// the read: a reload that no reader waits for logs nothing else.
    async fn load(reads: &Reads, kind: &WidgetKind, read: C::Read) -> Result<C::Data, LoadError> {
        let loaded = Self::loaded(reads, kind, read.clone()).await;

        if let Err(error) = &loaded {
            tracing::warn!(
                service = C::NAME,
                widget = kind.name(),
                ?read,
                error = %Failure::chain(error),
                "could not load a widget's card: the one kept, if any, is served as it was"
            );
        }

        loaded
    }

    /// The card: the service the declaration names, resolved now, its client, and `C`'s load.
    async fn loaded(reads: &Reads, kind: &WidgetKind, read: C::Read) -> Result<C::Data, LoadError> {
        let found = Declared::of(kind);
        let options = C::options(found)
            .ok_or_else(|| LoadError::refused(format!("not a widget of {}", C::NAME)))?;
        let client = C::client(&reads.service(&found).await?)?;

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
