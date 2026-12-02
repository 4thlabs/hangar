//! Whether the server is up, for the healthcheck of its image.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What the health route answers: the server is up, at this version, since this time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServerHealth {
    /// The version of the server, as its crates give it.
    pub version: String,
    /// When this server started, in RFC 3339: another value is another server, as after an update recreated it. Later
    /// pages wait on it, as the page of an update waits for the server that replaces its own: it stays in `/health`.
    pub started_at: String,
}

quoll::group! {
    /// The server's health, which needs no session.
    pub group Health {
        /// Answers 200 while the server serves: the healthcheck of the image.
        GET "/health" => check() -> ServerHealth;
    }
}
