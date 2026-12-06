//! The routes of the group `Store`: the store's state and its sync, its apps with their filters and counts, installing
//! and uninstalling one, and the template of a new app.

use hangar_api::{
    AppCounts, AppFilter, ErrorCode, NewAppTemplate, StoreApp, StoreApps, StoreServer, StoreStatus,
    StoreSync,
};
use hangar_core::{ComposeCommand, ComposeError, StoreError};
use quoll::{Error, Response, Result};

use super::StoreState;
use super::command_log::CommandLog;
use crate::App;
use crate::auth::SignedIn;
use crate::failure::Failure;
use crate::services::Service;
use crate::store_files::{Apps, StoreFiles};

impl StoreState {
    /// What a new app starts from: what Hangar needs to list it, a name, an icon, a service with its container.
    const NEW_APP: &str = "name: My app
x-hangar:
  icon: https://cdn.jsdelivr.net/gh/selfhst/icons@main/webp/docker.webp
services:
  my-app:
    image: nginx:latest
    container_name: my-app
    restart: unless-stopped
";

    /// Every app of the store.
    async fn apps(&self) -> Result<Vec<StoreApp>> {
        let apps = self
            .files
            .apps()
            .await
            .map_err(|error| StoreFiles::failure(ErrorCode::AppsUnreadable, &error))?;

        Ok(apps.all.iter().cloned().map(|app| self.view(app)).collect())
    }

    /// The app `id` of the store, if the store carries it.
    pub(super) async fn find(&self, id: &str) -> Result<Option<StoreApp>> {
        Ok(self.apps().await?.into_iter().find(|app| app.id == id))
    }

    /// The app `id` as the kept apps have it, whether it is installed read from its link on the disk now: an install
    /// or an uninstall acts on the link, and one added or removed by hand may not be seen yet, on a mount that sends
    /// no event.
    async fn find_linked(&self, id: &str) -> Result<Option<StoreApp>> {
        let apps = self
            .files
            .apps()
            .await
            .map_err(|error| StoreFiles::failure(ErrorCode::AppsUnreadable, &error))?;

        self.linked(self.found(&apps, id)).await
    }

    /// Whether the `compose.yml` of the app `id` loads as compose will read it: as it is written now.
    async fn compose_loads(&self, id: &str) -> Result<bool> {
        self.store
            .compose_loads(id)
            .await
            .map_err(|error| Failure::store(ErrorCode::AppsUnreadable, &error))
    }

    /// `app`, whether it is installed read from its link on the disk now.
    async fn linked(&self, app: Option<StoreApp>) -> Result<Option<StoreApp>> {
        let Some(mut app) = app else {
            return Ok(None);
        };

        app.installed = self
            .store
            .is_linked(&app.id)
            .await
            .map_err(|error| Failure::store(ErrorCode::AppsUnreadable, &error))?;

        Ok(Some(app))
    }

    /// The app `id` among `apps`, as the page shows it.
    fn found(&self, apps: &Apps, id: &str) -> Option<StoreApp> {
        apps.all
            .iter()
            .find(|app| app.id == id)
            .cloned()
            .map(|app| self.view(app))
    }

    /// `app`, once its link on the disk says it is `installed` now, or not: what an install or an uninstall checks it
    /// did. The link alone is read, as a `hangar.yml` being written meanwhile would give the last whole read.
    async fn confirmed(
        &self,
        mut app: StoreApp,
        installed: bool,
        failed: ErrorCode,
    ) -> Result<StoreApp> {
        match self.store.is_linked(&app.id).await {
            Ok(linked) if linked == installed => {
                app.installed = installed;

                Ok(app)
            }
            Ok(_) => Err(Failure::logged(failed, &Unconfirmed)),
            Err(error) => Err(Failure::logged(failed, &error)),
        }
    }

    /// The 404 of an app the store does not carry.
    pub(super) fn unknown(id: &str) -> Error {
        tracing::warn!(app = ?id, "an unknown app was asked for");

        ErrorCode::UnknownApp { app: id.to_owned() }.into()
    }

    /// Installs the app `id`, unless it is already: links it, then seeds the variables its files reference. A 409 while
    /// a compose batch holds it.
    async fn install(&self, id: &str) -> Result<StoreApp> {
        let _claim = self.locks.claim_change(id)?;
        let _change = self.change().await?;
        let Some(app) = self.find_linked(id).await? else {
            return Err(Self::unknown(id));
        };

        if app.installed {
            return Ok(app);
        }

        let failed = || ErrorCode::InstallFailed {
            app: app.name.clone(),
        };

        let installed = self.store.install_app(&app.id).await;

        // Linked, or not, and its variables seeded: the route tells the rest of the server. An app the last read
        // listed, which the core no longer reads, its folder gone or its `compose.yml` broken since, is not the
        // store's.
        installed.map_err(|error| match error {
            StoreError::UnknownApp { .. } => Self::unknown(id),
            error => Failure::store(failed(), &error),
        })?;

        let failed = failed();

        self.confirmed(app, true, failed).await
    }

    /// Uninstalls the app `id`, unless it is not installed: `docker compose down` first, as once its link is gone its
    /// compose files are out of reach, and what runs an orphan Hangar can no longer manage; then its link.
    ///
    /// An app installed that the store no longer reads, its folder gone, its `compose.yml` or `hangar.yml` broken, goes
    /// by its link alone, as the core's `uninstall_app` does. A 409 while a compose batch holds it, which would bring
    /// back what `down` took down; a batch is refused while this runs.
    async fn uninstall(&self, id: &str) -> Result<StoreApp> {
        let _claim = self.locks.claim_change(id)?;
        let _change = self.change().await?;
        // The kept apps, as an install's, and the link as it is now: what it acts on.
        let app = match self.files.apps().await {
            Ok(apps) => self.linked(self.found(&apps, id)).await?,
            Err(error) => match StoreFiles::store_error(&error) {
                Some(StoreError::Config { .. }) => {
                    tracing::warn!(app = ?id, error = %Failure::chain(&error), "uninstalling by the link alone");
                    None
                }
                Some(
                    StoreError::DataDirNotSet
                    | StoreError::NotUtf8 { .. }
                    | StoreError::Io { .. }
                    | StoreError::Git { .. }
                    | StoreError::NotInstalled
                    | StoreError::InvalidName { .. }
                    | StoreError::InvalidAppId { .. }
                    | StoreError::InTheWay { .. }
                    | StoreError::InvalidVariable { .. }
                    | StoreError::UnwritableValue { .. }
                    | StoreError::UnknownApp { .. }
                    | StoreError::SharedFile { .. }
                    | StoreError::AppExists { .. }
                    | StoreError::InvalidPath { .. }
                    | StoreError::ThroughFile { .. }
                    | StoreError::OutsideApp { .. }
                    | StoreError::HiddenFile { .. }
                    | StoreError::BrokenSymlink { .. }
                    | StoreError::NoSuchFile { .. }
                    | StoreError::NotAFile { .. }
                    | StoreError::TooLarge { .. }
                    | StoreError::Binary { .. }
                    | StoreError::NotUtf8Text { .. }
                    | StoreError::FileExists { .. }
                    | StoreError::FileAppeared { .. }
                    | StoreError::Interrupted { .. }
                    | StoreError::InvalidFile { .. }
                    | StoreError::Rejected { .. }
                    | StoreError::Unchecked { .. },
                )
                | None => return Err(StoreFiles::failure(ErrorCode::AppsUnreadable, &error)),
            },
        };

        // The app's `compose.yml` as compose will read it, as it is written, not as the last whole read keeps it: one
        // that does not load now goes by its link alone, as compose could not take it down.
        let app = match app {
            Some(app) if app.installed && !self.compose_loads(&app.id).await? => {
                tracing::warn!(app = ?id, "its compose.yml does not load: uninstalling by the link alone");
                None
            }
            app => app,
        };

        match app {
            Some(app) if !app.installed => Ok(app),
            Some(app) => self.take_down(app).await,
            None => self.unlink(id).await,
        }
    }

    /// Uninstalls `app`, which the store reads: its link is removed once compose has taken it down, or kept, and its
    /// stack removed when this node is a manager and the swarm runs one of it, while its `compose.swarm.yml` is still
    /// in reach; a stack left is notified, and does not keep the app installed.
    async fn take_down(&self, app: StoreApp) -> Result<StoreApp> {
        let failed = || ErrorCode::UninstallFailed {
            app: app.name.clone(),
        };
        let down = CommandLog::lines("docker compose down", app.id.clone());

        self.compose
            .run(&app.id, ComposeCommand::Down, down)
            .await
            .map_err(|error| match error {
                // A fresh data directory's `.env.global`, which compose cannot run without, could not be created.
                ComposeError::Env { .. } => Failure::logged(ErrorCode::EnvSaveFailed, &error),
                ComposeError::InvalidProject { .. }
                | ComposeError::NotInstalled { .. }
                | ComposeError::OptionBeforeCommand { .. }
                | ComposeError::EmptyBatch
                | ComposeError::AttachedBatch { .. }
                | ComposeError::NotUtf8 { .. }
                | ComposeError::Failed { .. }
                | ComposeError::Invalid { .. }
                | ComposeError::Unchecked { .. } => Failure::logged(failed(), &error),
            })?;
        self.swarm.remove_on_uninstall(&app.id).await;
        // The route tells the rest of the server, whatever it answered.
        self.store
            .uninstall_app(&app.id)
            .await
            .map_err(|error| Failure::logged(failed(), &error))?;

        let failed = failed();

        self.confirmed(app, false, failed).await
    }

    /// Uninstalls `id`, which the store no longer reads, by its link: `docker compose down` as far as compose can read
    /// what is left of it, then the link removed all the same, as nothing else would ever remove it. A 404 without one.
    async fn unlink(&self, id: &str) -> Result<StoreApp> {
        let failed = || ErrorCode::UninstallFailed { app: id.to_owned() };
        let is_linked = match self.store.is_linked(id).await {
            Ok(is_linked) => is_linked,
            Err(StoreError::InvalidAppId { .. }) => false,
            Err(
                error @ (StoreError::DataDirNotSet
                | StoreError::NotUtf8 { .. }
                | StoreError::Io { .. }
                | StoreError::Git { .. }
                | StoreError::Config { .. }
                | StoreError::NotInstalled
                | StoreError::InvalidName { .. }
                | StoreError::InTheWay { .. }
                | StoreError::InvalidVariable { .. }
                | StoreError::UnwritableValue { .. }
                | StoreError::UnknownApp { .. }
                | StoreError::SharedFile { .. }
                | StoreError::AppExists { .. }
                | StoreError::InvalidPath { .. }
                | StoreError::ThroughFile { .. }
                | StoreError::OutsideApp { .. }
                | StoreError::HiddenFile { .. }
                | StoreError::BrokenSymlink { .. }
                | StoreError::NoSuchFile { .. }
                | StoreError::NotAFile { .. }
                | StoreError::TooLarge { .. }
                | StoreError::Binary { .. }
                | StoreError::NotUtf8Text { .. }
                | StoreError::FileExists { .. }
                | StoreError::FileAppeared { .. }
                | StoreError::Interrupted { .. }
                | StoreError::InvalidFile { .. }
                | StoreError::Rejected { .. }
                | StoreError::Unchecked { .. }),
            ) => {
                return Err(Failure::logged(failed(), &error));
            }
        };

        if !is_linked {
            return Err(Self::unknown(id));
        }

        let down = CommandLog::lines("docker compose down", id);

        if let Err(error) = self.compose.run(id, ComposeCommand::Down, down).await {
            tracing::warn!(
                app = %id,
                error = %Failure::chain(&error),
                "an app the store no longer reads could not be taken down: its link is removed all the same"
            );
        }

        self.store
            .uninstall_app(id)
            .await
            .map_err(|error| Failure::logged(failed(), &error))?;

        Ok(StoreApp {
            id: id.to_owned(),
            name: id.to_owned(),
            icon: None,
            installed: false,
            swarm_ready: false,
            url: None,
        })
    }

    /// The listing of `all` that `filters` keeps, all of them for none, and how many each filter keeps.
    fn listing(all: Vec<StoreApp>, filters: &[AppFilter]) -> StoreApps {
        let installed = all.iter().filter(|app| app.installed).count();
        let counts = AppCounts {
            installed,
            available: all.len() - installed,
        };
        let apps = all
            .into_iter()
            .filter(|app| filters.is_empty() || filters.contains(&Self::filter(app)))
            .collect();

        StoreApps { apps, counts }
    }

    /// The filter `app` falls under.
    fn filter(app: &StoreApp) -> AppFilter {
        if app.installed {
            AppFilter::Installed
        } else {
            AppFilter::Available
        }
    }

    /// `app` as the page shows it: its URL that of its container, when the reverse proxy serves it.
    fn view(&self, app: hangar_core::StoreApp) -> StoreApp {
        let url = app
            .routed
            .then(|| Service::app_url(&app.container_name, &self.domain));

        StoreApp {
            id: app.id,
            name: app.name,
            icon: app.icon,
            installed: app.installed,
            swarm_ready: app.swarm_ready,
            url,
        }
    }
}

/// An install or an uninstall that ran, after which the app is not as it should be: another process, the Waku version
/// say, changed it meanwhile.
#[derive(Debug, thiserror::Error)]
#[error("the app is not as the change left it")]
struct Unconfirmed;

impl StoreServer for App {
    async fn status(&self, _: &SignedIn) -> Result<Response<StoreStatus>> {
        let store = &self.store;

        Ok(Response::new(StoreStatus {
            url: store.store.url().to_owned(),
            installed: store.store.is_installed().await,
            sync: store.last_sync(),
        }))
    }

    async fn sync(&self, _: &SignedIn) -> Result<Response<StoreSync>> {
        Ok(Response::new(self.store.start_sync().await?))
    }

    async fn apps(&self, _: &SignedIn, filter: Vec<AppFilter>) -> Result<Response<StoreApps>> {
        let all = self.store.apps().await?;

        Ok(Response::new(StoreState::listing(all, &filter)))
    }

    async fn install(&self, _: &SignedIn, id: String) -> Result<Response<StoreApp>> {
        let installed = self.store.install(&id).await;

        // A failure may have linked it all the same.
        self.store.installed_changed().await;

        Ok(Response::new(installed?))
    }

    async fn uninstall(&self, _: &SignedIn, id: String) -> Result<Response<StoreApp>> {
        let uninstalled = self.store.uninstall(&id).await;

        // A failure may have taken it down, or unlinked it, all the same.
        self.store.installed_changed().await;

        Ok(Response::new(uninstalled?))
    }

    async fn new_app(&self, _: &SignedIn) -> Result<Response<NewAppTemplate>> {
        Ok(Response::new(NewAppTemplate {
            compose: StoreState::NEW_APP.to_owned(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use hangar_api::{AppFilter, ErrorCode, StoreApp};
    use hangar_core::Runtime;

    use super::StoreState;
    use crate::store::sync::tests::Fixture;

    fn app(id: &str, installed: bool) -> StoreApp {
        StoreApp {
            id: id.to_owned(),
            name: id.to_owned(),
            icon: None,
            installed,
            swarm_ready: false,
            url: None,
        }
    }

    fn ids(filters: &[AppFilter]) -> Vec<String> {
        let all = vec![app("alpha", true), app("beta", false), app("gamma", false)];

        StoreState::listing(all, filters)
            .apps
            .into_iter()
            .map(|app| app.id)
            .collect()
    }

    #[tokio::test]
    async fn installs_an_app_whose_link_was_removed_by_hand_before_the_server_sees_it() {
        let fixture = Fixture::new();
        let state = fixture
            .state_of(
                fixture.remote.to_str().expect("UTF-8"),
                Runtime::new(),
                false,
            )
            .await;

        state.start_sync().await.expect("no batch runs");
        state.sync_ended().await.expect("a sync");

        let link = fixture.data().join("app-installed/alpha");
        let kept = state.files.apps().await.expect("the apps");

        assert!(kept.all[0].installed, "linked by the sync, and kept so");

        // Removed by hand on a mount that sends no event: what the server keeps still says installed.
        std::fs::remove_file(&link).expect("removed");

        assert!(state.files.apps().await.expect("the apps").all[0].installed);

        let installed = state.install("alpha").await.expect("installed");

        assert!(installed.installed);
        assert!(link.is_symlink(), "linked again, by the link as it is now");
    }

    #[tokio::test]
    async fn knows_no_app_added_to_the_store_by_hand_unseen_until_the_next_sync() {
        let fixture = Fixture::new();
        let state = fixture
            .state_of(
                fixture.remote.to_str().expect("UTF-8"),
                Runtime::new(),
                false,
            )
            .await;

        state.start_sync().await.expect("no batch runs");
        state.sync_ended().await.expect("a sync");

        // Added by hand on a mount that sends no event: an install acts on the apps the server keeps.
        let beta = fixture.data().join("app-store/store/beta");

        std::fs::create_dir_all(&beta).expect("created");
        std::fs::write(beta.join("compose.yml"), "services: {}\n").expect("written");

        let unknown = state.install("beta").await.expect_err("unknown");

        assert_eq!(
            ErrorCode::read(&unknown.into_answered()),
            Some(ErrorCode::UnknownApp {
                app: "beta".to_owned()
            })
        );

        // A sync reads the store again, even with nothing to pull.
        state.start_sync().await.expect("no batch runs");
        state.sync_ended().await.expect("a sync");

        assert!(state.install("beta").await.expect("installed").installed);
    }

    #[test]
    fn keeps_the_apps_of_the_filters_or_all_of_them_for_none() {
        assert_eq!(ids(&[]), ["alpha", "beta", "gamma"]);
        assert_eq!(ids(&[AppFilter::Installed]), ["alpha"]);
        assert_eq!(ids(&[AppFilter::Available]), ["beta", "gamma"]);
        assert_eq!(
            ids(&[AppFilter::Installed, AppFilter::Available]),
            ["alpha", "beta", "gamma"]
        );
    }

    #[test]
    fn counts_every_app_whatever_the_filters() {
        let all = vec![app("alpha", true), app("beta", false), app("gamma", false)];
        let listing = StoreState::listing(all, &[AppFilter::Installed]);

        assert_eq!(listing.counts.installed, 1);
        assert_eq!(listing.counts.available, 2);
    }
}
