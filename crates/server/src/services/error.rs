//! Why a widget loaded nothing, which the log says whole and the page as `widgets.unavailable`.

use std::error::Error as StdError;
use std::sync::Arc;

use http::StatusCode;

/// Why a widget's load, or a part of it, gave nothing.
#[derive(Debug, thiserror::Error)]
pub(crate) enum LoadError {
    /// A call to its service failed: no answer, an error, or an answer the widget does not read.
    #[error("could not {action}")]
    Call {
        /// What the call was for, as `read gluetun's public address`.
        action: String,
        #[source]
        source: Box<dyn StdError + Send + Sync>,
    },
    /// The service answered, but not with what the widget shows, or the widget cannot ask it.
    #[error("{0}")]
    Refused(String),
    /// What the store says of the widget's app could not be read.
    #[error("could not read the {what} of the store")]
    Store {
        /// What was read, as `apps`.
        what: &'static str,
        #[source]
        source: hangar_core::StoreError,
    },
    /// The load panicked: a bug, which the next load may not meet.
    #[error("the load of a {name} panicked")]
    Panicked {
        /// What was loaded, as the cache names it.
        name: &'static str,
    },
}

impl LoadError {
    /// The error of a call that was to `action`, for `map_err`.
    pub(crate) fn call<E>(action: impl Into<String>) -> impl FnOnce(E) -> Self
    where
        E: StdError + Send + Sync + 'static,
    {
        let action = action.into();

        move |source| Self::Call {
            action,
            source: Box::new(source),
        }
    }

    /// The error of a service whose answer the widget cannot show, or of a widget that cannot ask it.
    pub(crate) fn refused(reason: impl Into<String>) -> Self {
        Self::Refused(reason.into())
    }
}

/// What a call that may name an item its service does not have gives: `None` for a fact of the data that a card leaves
/// out, as a repository with no release. Any other error stays one, and fails the card's load.
pub(crate) trait Found<T, E> {
    /// The value, `None` for a 404: an item the service does not have.
    ///
    /// # Errors
    ///
    /// The call's error, when it is not a 404.
    fn found(self) -> Result<Option<T>, quoll::Error<E>>;

    /// The value of one item of a fan-out, a repository, an owner or a symbol, or why it is [`Missing`]: a 404, or a
    /// 403 or a 451, [`is_withheld`], an item the service does not show the key, as a private account or a repository
    /// blocked. [`gathered`] leaves them out, unless every item is withheld.
    ///
    /// # Errors
    ///
    /// The call's error, when it is none of these.
    fn item(self) -> Result<Result<T, Missing>, quoll::Error<E>>;
}

impl<T, E> Found<T, E> for Result<T, quoll::Error<E>>
where
    quoll::Error<E>: StdError + Send + Sync + 'static,
{
    fn found(self) -> Result<Option<T>, quoll::Error<E>> {
        match self {
            Ok(value) => Ok(Some(value)),
            Err(error) if error.status() == Some(StatusCode::NOT_FOUND) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn item(self) -> Result<Result<T, Missing>, quoll::Error<E>> {
        match self {
            Ok(value) => Ok(Ok(value)),
            Err(error) if error.status() == Some(StatusCode::NOT_FOUND) => Ok(Err(Missing::Absent)),
            Err(error) if error.status().is_some_and(is_withheld) => {
                Ok(Err(Missing::Withheld(Arc::new(error))))
            }
            Err(error) => Err(error),
        }
    }
}

/// Why one item of a fan-out gave nothing, which the card leaves out.
#[derive(Debug, Clone)]
pub(crate) enum Missing {
    /// A fact of the data: the service does not have the item, a 404, or says it knows nothing of it.
    Absent,
    /// The service withholds the item from the key, a 403 or a 451: its answer. On some items, a fact of the data; on
    /// every item of the fan-out, a refusal of the key or a limit, which fails the card.
    Withheld(Arc<dyn StdError + Send + Sync>),
}

/// The items of one fan-out, those [`Missing`] left out.
///
/// # Errors
///
/// When every item is withheld: the key is refused or a limit reached, not a fact of the data. The error is to
/// `action`, the last refusal its cause.
pub(crate) fn gathered<T>(
    items: impl IntoIterator<Item = Result<T, Missing>>,
    action: impl FnOnce() -> String,
) -> Result<Vec<T>, LoadError> {
    let mut found = Vec::new();
    let mut withheld = None;
    let mut every_withheld = true;

    for item in items {
        match item {
            Ok(value) => {
                found.push(value);
                every_withheld = false;
            }
            Err(Missing::Absent) => every_withheld = false,
            Err(Missing::Withheld(refusal)) => withheld = Some(refusal),
        }
    }

    match withheld {
        Some(refusal) if every_withheld => Err(LoadError::call(action())(refusal)),
        _ => Ok(found),
    }
}

/// Whether `status` says the service withholds an item from the key, a 403 or a 451: a fact of the data, which the card
/// leaves out, when it is of one item of a fan-out.
pub(crate) fn is_withheld(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::FORBIDDEN | StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS
    )
}
