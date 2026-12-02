//! Hangar's update of itself: the image it pulls, and the relay container that pulls it and recreates Hangar's
//! compose service, which outlives the server it replaces.

use quoll::Accepted;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Whether Hangar can update itself where it runs, and from which image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SelfUpdateView {
    /// It can: an update pulls `image` and recreates Hangar's service if the image changed.
    Ready {
        /// The reference Hangar was started from, such as `ghcr.io/4thlabs/hangar:latest`.
        image: String,
        /// How the last update ended, by its relay's exit code; none when no relay has ended since it was last removed.
        last: Option<SelfUpdateOutcome>,
    },
    /// It cannot, or not now.
    Unavailable {
        /// Why.
        reason: SelfUpdateUnavailable,
    },
}

/// How an update of Hangar ended, by the exit code of its relay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SelfUpdateOutcome {
    /// The relay exited with 0: the image was pulled, and Hangar recreated if it changed.
    Succeeded,
    /// The relay exited with another code, or the daemon reports it dead: the update failed, and Hangar runs as
    /// before.
    Failed,
}

/// Why Hangar cannot update itself where it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SelfUpdateUnavailable {
    /// Hangar does not run in a Docker container: its hostname names none.
    NoContainer,
    /// Hangar's container was not created by Docker Compose: it lacks compose's labels.
    NoCompose,
    /// An update runs: its relay, `hangar-self-update`, runs.
    InProgress,
}

/// An update that started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SelfUpdateStarted {
    /// The image it pulls.
    pub image: String,
}

quoll::group! {
    /// Hangar's update of itself.
    #[auth(crate::Session)]
    pub group SelfUpdate {
        /// The image an update pulls, or why Hangar cannot update itself where it runs.
        GET "/self-update" => status() -> SelfUpdateView;

        /// Starts an update: a relay container, `hangar-self-update`, from the image Hangar runs, pulls Hangar's image,
        /// then recreates its compose service alone, apart from the request, and stays once done, for `docker logs`.
        /// If the image changed, the server stops soon after the answer. A 409 when Hangar cannot update itself where
        /// it runs, or while an update runs.
        POST "/self-update" => start() -> Accepted<SelfUpdateStarted>;
    }
}
