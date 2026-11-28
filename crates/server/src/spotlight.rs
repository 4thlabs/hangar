//! The search palette's route: the installed apps, read from the store alone, so that the palette lists them with
//! Docker down, as the Waku version's `spotlight-apps.ts` does.

use std::sync::Arc;

use hangar_api::{ErrorCode, SpotlightApp, SpotlightServer};
use hangar_core::{Runtime, Store, StoreApp};
use quoll::{Response, Result};

use crate::auth::SignedIn;
use crate::failure::Failure;
use crate::services::Service;
use crate::{App, Settings};

/// What the palette's route runs on: the store, and the domain the apps are served under.
#[derive(Debug)]
pub(crate) struct SpotlightState {
    store: Store<Runtime>,
    /// The domain the apps are served under, `<container>.<DOMAIN>`.
    domain: String,
}

impl SpotlightState {
    /// The palette of the store of `settings`, read with `runtime`.
    pub(crate) fn new(settings: &Settings, runtime: Runtime) -> Arc<Self> {
        Arc::new(Self {
            store: Store::new(
                settings.store_url.clone(),
                settings.data_dir.clone(),
                runtime,
            ),
            domain: settings.domain.clone(),
        })
    }

    /// The installed apps, by name, then by id for two of one name; none before the store is cloned.
    async fn apps(&self) -> Result<Vec<SpotlightApp>> {
        let mut apps: Vec<SpotlightApp> = self
            .store
            .installed_apps()
            .await
            .map_err(|error| Failure::store(ErrorCode::AppsUnreadable, &error))?
            .into_iter()
            .map(|app| self.view(app))
            .collect();

        // By name as a reader sorts them, whatever their case.
        apps.sort_by_cached_key(|app| (app.name.to_lowercase(), app.id.clone()));

        Ok(apps)
    }

    /// `app` as the palette lists it: its URL that of its container, when the reverse proxy serves it.
    fn view(&self, app: StoreApp) -> SpotlightApp {
        let url = app
            .routed
            .then(|| Service::app_url(&app.container_name, &self.domain));

        SpotlightApp {
            id: app.id,
            name: app.name,
            icon: app.icon,
            url,
        }
    }
}

impl SpotlightServer for App {
    async fn apps(&self, _: &SignedIn) -> Result<Response<Vec<SpotlightApp>>> {
        Ok(Response::new(self.spotlight.apps().await?))
    }
}
