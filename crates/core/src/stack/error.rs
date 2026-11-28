//! The errors of the stacks.

use crate::{RunError, StoreError};

use super::StackCommand;

/// A `docker stack` command that failed, or that was refused before it ran.
#[derive(Debug, thiserror::Error)]
pub enum StackError {
    /// The app cannot run in the swarm: it is not installed, or has no `compose.swarm.yml` with content.
    #[error("{app} is not a swarm app: it is not installed, or has no compose.swarm.yml")]
    NotSwarmApp {
        /// The app.
        app: String,
    },

    /// No command was given.
    #[error("name a swarm command: {verbs}")]
    NoCommand {
        /// The commands there are.
        verbs: &'static str,
    },

    /// The verb names no command.
    #[error("unknown swarm command `{verb}`: {verbs}")]
    UnknownCommand {
        /// The verb.
        verb: String,
        /// The commands there are.
        verbs: &'static str,
    },

    /// A `logs` names no service: `docker stack` has no logs of its own, those of one service are read.
    #[error("name a service of the app: swarm <app> logs <service>")]
    MissingService,

    /// `.env.global`, whose variables the stack is interpolated with, cannot be read, or seeded for a deploy.
    #[error(".env.global could not be read or seeded")]
    Env {
        /// Why.
        #[source]
        source: Box<StoreError>,
    },

    /// `docker` failed on the app's stack.
    #[error("{command} failed on {app}")]
    Failed {
        /// The app.
        app: String,
        /// The command, boxed, as it is the largest part of the error.
        command: Box<StackCommand>,
        /// The failed run, with docker's stderr.
        #[source]
        source: RunError,
    },
}
