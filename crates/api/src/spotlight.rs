//! The search palette: what it finds that the server knows, the installed apps. The page's own pages it knows itself.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// An installed app, as the search palette lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpotlightApp {
    /// Its id: its folder under `store/`, its compose project, and its page's.
    pub id: String,
    /// Its display name: `x-hangar.name`, else the compose file's `name`, else its id capitalized.
    pub name: String,
    /// The URL of its icon, `x-hangar.icon`.
    pub icon: Option<String>,
    /// Where the browser opens it, `https://<container>.<DOMAIN>`, when its main service sets `traefik.enable=true`;
    /// `None` for an app the reverse proxy does not serve, as a database or a VPN sidecar.
    pub url: Option<String>,
}

quoll::group! {
    /// What the search palette finds on the server.
    #[auth(crate::Session)]
    pub group Spotlight {
        /// The installed apps, by name, read from the store alone, so that the palette lists them with Docker down.
        GET "/spotlight/apps" => apps() -> Vec<SpotlightApp>;
    }
}
