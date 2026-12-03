//! The dashboard's widgets: where `hangar.yml` places them, and the key of each placement, which its card's reads of
//! its service, through the routes of `Services`, go by.

mod placement;
mod routes;

use std::sync::Arc;

use crate::Settings;
use crate::store_files::StoreFiles;
pub(crate) use placement::Placement;

/// What the widgets' route runs on: the store's files, whose `hangar.yml` places them, and the domain their links are
/// under.
#[derive(Debug)]
pub(crate) struct WidgetsState {
    files: StoreFiles,
    /// The domain the apps are served under, which a service's default link is under.
    domain: String,
}

impl WidgetsState {
    /// The widgets of `files`, the store's, under the domain of `settings`.
    pub(crate) fn new(settings: &Settings, files: StoreFiles) -> Arc<Self> {
        Arc::new(Self {
            files,
            domain: settings.domain.clone(),
        })
    }
}
