//! Hangar's update of itself, on the core's: the image it pulls, read from its container's compose labels, and the
//! relay container that pulls it and recreates Hangar's service.

use std::sync::Arc;

use hangar_api::{
    ErrorCode, SelfUpdateOutcome, SelfUpdateRun, SelfUpdateServer, SelfUpdateStarted,
    SelfUpdateUnavailable, SelfUpdateView,
};
use hangar_core::{Docker, SelfUpdateError};
use quoll::{Response, Result};
use tokio::sync::Mutex;

use crate::auth::SignedIn;
use crate::failure::Failure;
use crate::{App, Settings};

/// What the routes of the update run on: the daemon, and the container the server runs in.
#[derive(Debug)]
pub(crate) struct SelfUpdateState {
    docker: Docker,
    /// The server's hostname, which names its container.
    hostname: Option<String>,
    /// Held while an update starts, from the check that no relay runs to the one started: two starts at once would
    /// otherwise both find none, and the second fail on the relay's name.
    starting: Mutex<()>,
}

impl SelfUpdateState {
    /// The update of the server of `settings`, on the daemon of `docker`.
    pub(crate) fn new(settings: &Settings, docker: Docker) -> Arc<Self> {
        Arc::new(Self {
            docker,
            hostname: settings.hostname.clone(),
            starting: Mutex::new(()),
        })
    }

    /// The image an update pulls, or why there can be none.
    async fn status(&self) -> Result<SelfUpdateView> {
        let status = self
            .docker
            .self_update_status(self.hostname.as_deref())
            .await
            .map_err(|error| Failure::logged(ErrorCode::DockerUnavailable, &error))?;
        let run = status.run.map(Self::run);

        Ok(match status.target {
            Ok(target) => SelfUpdateView::Ready {
                image: target.image,
                run,
            },
            Err(reason) => SelfUpdateView::Unavailable {
                reason: Self::reason(reason),
                run,
            },
        })
    }

    /// Starts the relay of an update, one at a time.
    async fn start(&self) -> Result<SelfUpdateStarted> {
        let _starting = self.starting.lock().await;

        match self
            .docker
            .start_self_update(self.hostname.as_deref())
            .await
        {
            Ok(target) => Ok(SelfUpdateStarted {
                image: target.image,
            }),
            Err(SelfUpdateError::Unavailable(reason)) => {
                tracing::warn!(%reason, "the update of Hangar was refused");

                Err(Self::refusal(reason).into())
            }
            Err(SelfUpdateError::Docker(error)) => {
                Err(Failure::logged(ErrorCode::SelfUpdateStartFailed, &error))
            }
        }
    }

    /// The contract's `reason`.
    fn reason(reason: hangar_core::SelfUpdateUnavailable) -> SelfUpdateUnavailable {
        match reason {
            hangar_core::SelfUpdateUnavailable::NoContainer => SelfUpdateUnavailable::NoContainer,
            hangar_core::SelfUpdateUnavailable::NoCompose => SelfUpdateUnavailable::NoCompose,
            hangar_core::SelfUpdateUnavailable::InProgress => SelfUpdateUnavailable::InProgress,
        }
    }

    /// The contract's `run`.
    fn run(run: hangar_core::SelfUpdateRun) -> SelfUpdateRun {
        SelfUpdateRun {
            outcome: run.outcome.map(|outcome| match outcome {
                hangar_core::SelfUpdateOutcome::Succeeded => SelfUpdateOutcome::Succeeded,
                hangar_core::SelfUpdateOutcome::Failed => SelfUpdateOutcome::Failed,
            }),
            created_this_server: run.created_this_server,
        }
    }

    /// The 409 of a start refused for `reason`.
    fn refusal(reason: hangar_core::SelfUpdateUnavailable) -> ErrorCode {
        match reason {
            hangar_core::SelfUpdateUnavailable::NoContainer => ErrorCode::SelfUpdateNoContainer,
            hangar_core::SelfUpdateUnavailable::NoCompose => ErrorCode::SelfUpdateNoCompose,
            hangar_core::SelfUpdateUnavailable::InProgress => ErrorCode::SelfUpdateInProgress,
        }
    }
}

impl SelfUpdateServer for App {
    async fn status(&self, _: &SignedIn) -> Result<Response<SelfUpdateView>> {
        Ok(Response::new(self.self_update.status().await?))
    }

    async fn start(&self, _: &SignedIn) -> Result<Response<SelfUpdateStarted>> {
        Ok(Response::new(self.self_update.start().await?))
    }
}
