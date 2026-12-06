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
        /// The last update; `null` when no relay is left.
        run: Option<SelfUpdateRun>,
    },
    /// It cannot, or not now.
    Unavailable {
        /// Why.
        reason: SelfUpdateUnavailable,
        /// The last update, or the one that runs; `null` when no relay is left, or when Hangar runs in no container or
        /// in one compose did not create.
        run: Option<SelfUpdateRun>,
    },
}

/// The last update of Hangar, as its relay `hangar-self-update` tells it, seen from the server that answers.
///
/// A page that waits for an update decides on this alone, in one answer, so that no two servers ever answer one of its
/// reads: `run` stays in both variants, written `null` rather than left out, as a view without it is another server's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SelfUpdateRun {
    /// How it ended; `null` while its relay runs.
    pub outcome: Option<SelfUpdateOutcome>,
    /// Whether the server that answers was created after this update started, both times by the daemon's clock: the
    /// update recreated Hangar, and this is the new server.
    pub created_this_server: bool,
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
    #[auth(crate::Session | Bearer)]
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{SelfUpdateOutcome, SelfUpdateRun, SelfUpdateUnavailable, SelfUpdateView};

    #[test]
    fn writes_the_run_in_both_states_even_with_no_relay() {
        let ready = SelfUpdateView::Ready {
            image: "ghcr.io/4thlabs/hangar:edge".to_owned(),
            run: None,
        };
        let running = SelfUpdateView::Unavailable {
            reason: SelfUpdateUnavailable::InProgress,
            run: Some(SelfUpdateRun {
                outcome: None,
                created_this_server: false,
            }),
        };
        let recreated = SelfUpdateView::Ready {
            image: "ghcr.io/4thlabs/hangar:edge".to_owned(),
            run: Some(SelfUpdateRun {
                outcome: Some(SelfUpdateOutcome::Succeeded),
                created_this_server: true,
            }),
        };

        assert_eq!(
            serde_json::to_value(ready).expect("JSON"),
            json!({ "state": "ready", "image": "ghcr.io/4thlabs/hangar:edge", "run": null })
        );
        assert_eq!(
            serde_json::to_value(running).expect("JSON"),
            json!({
                "state": "unavailable",
                "reason": "in_progress",
                "run": { "outcome": null, "createdThisServer": false },
            })
        );
        assert_eq!(
            serde_json::to_value(recreated).expect("JSON"),
            json!({
                "state": "ready",
                "image": "ghcr.io/4thlabs/hangar:edge",
                "run": { "outcome": "succeeded", "createdThisServer": true },
            })
        );
    }
}
