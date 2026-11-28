//! The errors of the swarm's reads and changes.

use super::super::DockerError;
use super::rules::{NodeAction, NodeRefusal};

/// A read or a change of the swarm that failed: refused by Hangar before anything was sent, refused by the daemon, or
/// a call that did not go through.
#[derive(Debug, thiserror::Error)]
pub enum SwarmError {
    /// The action does not apply to the node, as the daemon lists it now: nothing was sent.
    #[error("refused to {action} swarm node {node}: {refusal}")]
    Refused {
        /// The node's id.
        node: String,
        /// The action.
        action: NodeAction,
        /// Why it does not apply.
        refusal: NodeRefusal,
    },

    /// No node of the swarm has this id.
    #[error("no swarm node has the id {node}")]
    UnknownNode {
        /// The id asked for.
        node: String,
    },

    /// The stack has no service by this name.
    #[error("stack {stack} has no service {service}")]
    UnknownService {
        /// The stack.
        stack: String,
        /// The service's full name, as asked for.
        service: String,
    },

    /// A node label to set has a key a placement constraint cannot name: nothing was sent.
    #[error(
        "`{key}` cannot name a node label: letters, digits, `-`, `_` and `.`, from a letter or a digit, up to 128"
    )]
    InvalidLabelKey {
        /// The key.
        key: String,
    },

    /// A node label to set has a value of more than one line, or more than 255 characters: nothing was sent.
    #[error("the value of node label `{key}` is not one line of 255 characters at most")]
    InvalidLabelValue {
        /// The label's key.
        key: String,
    },

    /// The daemon answered an error of its own, in its own words, which say what to fix: an address it cannot choose,
    /// a token that was rotated, a quorum to keep, a node that is not a manager.
    #[error("the daemon refused to {action}: {message}")]
    Rejected {
        /// What was being done, such as `join a swarm`.
        action: &'static str,
        /// The status it answered.
        status: u16,
        /// Its message.
        message: String,
    },

    /// The daemon could not be reached, or answered without a message of its own.
    #[error(transparent)]
    Docker(#[from] DockerError),
}
