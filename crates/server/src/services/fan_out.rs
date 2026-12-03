//! The calls of a card's load to its service: its parts, and a call per item a part reads, a repository, a symbol, a
//! card, an owner.

use futures::future;
use tokio::sync::Semaphore;

use super::error::LoadError;

/// How many calls one load of a card has in flight at once, whichever of its parts makes them.
pub(crate) const CONCURRENT_CALLS: usize = 4;

/// The calls of one load of a card, at most [`CONCURRENT_CALLS`] in flight at once across all of its parts: a card of
/// many items stays under its service's rate limit, which it would otherwise reach by itself, and fail on, as a 429
/// fails the card. One for each load, shared by its parts.
#[derive(Debug)]
pub(crate) struct FanOut {
    permits: Semaphore,
}

impl FanOut {
    /// The calls of a load, none made yet.
    pub(crate) fn new() -> Self {
        Self {
            permits: Semaphore::new(CONCURRENT_CALLS),
        }
    }

    /// What each of `calls` gives, in their order, each started once a call of the load ends past the bound.
    ///
    /// # Errors
    ///
    /// The error of the first call that fails, the others dropped.
    pub(crate) async fn each<T, F>(
        &self,
        calls: impl IntoIterator<Item = F>,
    ) -> Result<Vec<T>, LoadError>
    where
        F: Future<Output = Result<T, LoadError>>,
    {
        future::try_join_all(calls.into_iter().map(|call| async move {
            let _permit = self
                .permits
                .acquire()
                .await
                .expect("the permits are never closed");

            call.await
        }))
        .await
    }
}

/// What a part of a card gives, `None` when the read does not ask it: the parts of a load go together through
/// `tokio::try_join!`, so that the first that fails drops the others, and their calls.
///
/// # Errors
///
/// The part's own.
pub(crate) async fn part<T>(
    asked: Option<impl Future<Output = Result<T, LoadError>>>,
) -> Result<Option<T>, LoadError> {
    match asked {
        Some(part) => part.await.map(Some),
        None => Ok(None),
    }
}
