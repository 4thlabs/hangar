//! Why a widget loaded nothing, which the log says whole and the page as `widgets.unavailable`.

use std::error::Error as StdError;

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

    /// The value of one item of a fan-out, a repository, an owner or a symbol: `None` for a 404, and for a 403 or a 451,
    /// [`is_withheld`], an item the service does not show the key, as a private account or a repository blocked.
    ///
    /// # Errors
    ///
    /// The call's error, when it is none of these.
    fn item(self) -> Result<Option<T>, quoll::Error<E>>;
}

impl<T, E> Found<T, E> for Result<T, quoll::Error<E>> {
    fn found(self) -> Result<Option<T>, quoll::Error<E>> {
        match self {
            Ok(value) => Ok(Some(value)),
            Err(error) if error.status() == Some(StatusCode::NOT_FOUND) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn item(self) -> Result<Option<T>, quoll::Error<E>> {
        match self.found() {
            Err(error) if error.status().is_some_and(is_withheld) => Ok(None),
            found => found,
        }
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
