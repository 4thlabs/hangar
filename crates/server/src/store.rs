//! The store of the data directory, on the core's [`Store`]: its apps, installed or uninstalled, its `hangar.yml`,
//! `.env.global`, the app editor, and the sync that clones or pulls it apart from the request. An uninstall takes the
//! app's stack down with its compose project.

mod apps;
mod command_log;
mod config;
mod editor;
mod env;
mod gate;
mod sync;

use std::sync::Arc;

use hangar_api::{ErrorCode, StoreSync};
use hangar_core::{Compose, Runtime, Store};
use tokio::sync::{Mutex, watch};

use crate::Settings;
use crate::app_locks::AppLocks;
use crate::docker::{DockerChange, DockerChanges};
use crate::notifications::Notifier;
use crate::store_files::StoreFiles;
use crate::swarm::SwarmState;
pub(crate) use command_log::CommandLog;
use gate::{Change, ChangeGate};

/// What the routes of the store, of `hangar.yml` and of `.env.global` run on. The sync outlives the request that
/// starts it, so the state is shared: `App` holds it in an `Arc`.
#[derive(Debug)]
pub(crate) struct StoreState {
    store: Store<Runtime>,
    /// What the server keeps of the store's files, which it invalidates as it writes them.
    files: StoreFiles,
    compose: Compose<Runtime>,
    /// The swarm, whose stack of an app an uninstall removes.
    swarm: Arc<SwarmState>,
    /// The last sync since the server started, which the page reads again.
    sync: watch::Sender<Option<StoreSync>>,
    /// The changes of the store, one at a time, and none while a sync runs.
    gate: ChangeGate,
    /// Held while a sync starts, from the check that none runs to the one started: what it reads of the store, cloned
    /// or not, is then what no other sync is changing.
    starting: Mutex<()>,
    notifier: Notifier,
    /// The apps each command holds: an install or an uninstall holds its app, as a compose batch does.
    locks: Arc<AppLocks>,
    /// Told when what is installed may have changed, for the Docker pages, which list the installed apps.
    docker_changes: DockerChanges,
    /// Told when `hangar.yml` may have changed: saved, or pulled with the store.
    config_changes: watch::Sender<()>,
    /// The domain the apps are served under, `<container>.<DOMAIN>`.
    domain: String,
}

impl StoreState {
    /// The store of the server's settings, its commands, `git` and `docker compose`, run by `runtime`; what it installs
    /// or uninstalls is told to the stats feed through `docker_changes`, the end of a sync filed with `notifier`, and
    /// an install or an uninstall holds its app in `locks`.
    pub(crate) fn new(
        settings: &Settings,
        files: StoreFiles,
        runtime: Runtime,
        docker_changes: DockerChanges,
        notifier: Notifier,
        locks: Arc<AppLocks>,
        swarm: Arc<SwarmState>,
    ) -> Arc<Self> {
        Arc::new(Self {
            store: Store::new(
                settings.store_url.clone(),
                settings.data_dir.clone(),
                runtime.clone(),
            ),
            files,
            compose: Compose::new(settings.data_dir.clone(), runtime),
            swarm,
            sync: watch::Sender::new(None),
            gate: ChangeGate::default(),
            starting: Mutex::new(()),
            notifier,
            locks,
            docker_changes,
            config_changes: watch::Sender::new(()),
            domain: settings.domain.clone(),
        })
    }

    /// The turn of a change of the store: `hangar.yml` saved, an app installed or uninstalled. The changes take
    /// turns; while a sync runs, a change is refused rather than wait for the network, and a sync waits for the
    /// changes in before it.
    ///
    /// # Errors
    ///
    /// A 409, `store.sync_running`, while a sync runs.
    pub(crate) async fn change(&self) -> quoll::Result<Change<'_>> {
        self.gate
            .enter()
            .await
            .ok_or_else(|| ErrorCode::SyncRunning.into())
    }

    /// Tells the followers of `hangar.yml`, the crons of the backups, that it may have changed: they read it again,
    /// once what the server keeps of it is dropped.
    pub(crate) fn config_changed(&self) {
        self.files.config_changed();
        self.config_changes.send_replace(());
    }

    /// Drops what the server keeps of `.env.global`, which a save may have written.
    pub(crate) fn env_changed(&self) {
        self.files.env_changed();
    }

    /// Drops what the server keeps of the store's apps, which the editor may have changed.
    pub(crate) fn apps_changed(&self) {
        self.files.apps_changed();
    }

    /// What tells each time `hangar.yml` may have changed, from now on.
    pub(crate) fn config_changes(&self) -> watch::Receiver<()> {
        self.config_changes.subscribe()
    }

    /// Tells the stats feed that the installed apps may have changed: it reads their containers again, and the server
    /// the store's apps and `.env.global`.
    pub(crate) fn installed_changed(&self) {
        self.files.apps_changed();
        // An install, a sync and a save of `hangar.yml` seed the variables the apps reference.
        self.files.env_changed();
        self.docker_changes.send(DockerChange::Containers);
    }
}
