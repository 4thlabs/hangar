//! Docker, read through a cache that the server keeps warm from its start and that the daemon's events keep fresh: the
//! containers of the compose projects, which the projects and each project's detail are made of, the registry digests
//! of the images on the host, the usage of the whole host, and the swarm. What the registries served at the last image
//! check tells which apps have an update. A page reads its route again every so often, and after the server's own
//! commands. The logs and the stats are streams of the daemon's, never kept.

mod cache;
mod routes;
mod stats;
mod views;

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures::StreamExt;
use hangar_core::{
    ComposeContainers, Docker, DockerOverview, ImageDigests, RegistryDigests, RunningImage,
    Runtime, Store, StoreApp, SwarmView,
};
use tokio::sync::broadcast;
use tokio::time::MissedTickBehavior;

use crate::Settings;
use crate::failure::Failure;
pub(crate) use cache::LoadError;
use cache::{Cached, Loaded, Policy};

/// What the Docker routes run on: the client of the daemon, the store, which says what is installed, what the cache
/// keeps of the daemon, and what the registries served at the last image check. Shared: `App` holds it in an `Arc`.
#[derive(Debug)]
pub(crate) struct DockerState {
    docker: Docker,
    store: Store<Runtime>,
    containers: Arc<Cached<ComposeContainers>>,
    /// The registry digests of the images on the host, which the containers' are read in.
    images: Arc<Cached<ImageDigests>>,
    /// What the registries served at the last image check; none before the first.
    registry: Mutex<Arc<RegistryDigests>>,
    overview: Arc<Cached<DockerOverview>>,
    /// The swarm as this node sees it.
    swarm: Arc<Cached<SwarmView>>,
    changes: DockerChanges,
    /// Set while the events of the containers wait out their batch.
    containers_batch: AtomicBool,
    /// Set while the events of the images wait out their batch.
    images_batch: AtomicBool,
    /// Set while the events of the overview wait out their batch.
    overview_batch: AtomicBool,
    /// Set while the events of the swarm wait out their batch.
    swarm_batch: AtomicBool,
    is_following: AtomicBool,
}

impl DockerState {
    /// How long the containers are kept, as the Waku version keeps them: the events reload them, and this is the net
    /// for a change they missed.
    const CONTAINERS: Policy = Policy {
        fresh: Duration::from_secs(60),
        stale: Duration::from_secs(120),
    };

    /// How long the overview is kept: it lists every image, container and volume of the host.
    const OVERVIEW: Policy = Policy {
        fresh: Duration::from_secs(300),
        stale: Duration::from_secs(3600),
    };

    /// How long the swarm is kept, as the Waku version keeps it: shortly, as the daemon sends no event for a task, and
    /// only time moves their counts. The page reads it again at the same pace.
    const SWARM: Policy = Policy {
        fresh: Duration::from_secs(10),
        stale: Duration::from_secs(60),
    };

    /// How often the server reads the swarm with no reader: a page that reads it more often keeps it fresher.
    const SWARM_WARM: Duration = Duration::from_secs(60);

    /// How long the events of the containers gather before they reload them: the first opens the batch, which the
    /// others join, so that a steady trickle cannot put the reload off as a debounce would.
    const CONTAINERS_BATCH: Duration = Duration::from_millis(250);

    /// How long the events of the overview gather: its reload reads the daemon's info and lists every image, container
    /// and volume, and its batch takes a whole `compose up`.
    const OVERVIEW_BATCH: Duration = Duration::from_secs(2);

    /// The state of `docker`, the store of the server's settings telling what is installed, and what changes sent to
    /// what follows them in the server.
    pub(crate) fn new(
        settings: &Settings,
        runtime: Runtime,
        docker: Docker,
        changes: DockerChanges,
    ) -> Arc<Self> {
        let containers = {
            let docker = docker.clone();

            Cached::new(
                "containers",
                Self::CONTAINERS,
                move || {
                    let docker = docker.clone();

                    async move { docker.containers().await }
                },
                Self::notifier(&changes, DockerChange::Containers),
            )
        };
        let images = {
            let docker = docker.clone();

            // Read with the containers: a change of the images changes which apps have an update.
            Cached::new(
                "images",
                Self::CONTAINERS,
                move || {
                    let docker = docker.clone();

                    async move { docker.image_digests().await }
                },
                Self::notifier(&changes, DockerChange::Containers),
            )
        };
        let overview = {
            let docker = docker.clone();

            Cached::new(
                "overview",
                Self::OVERVIEW,
                move || {
                    let docker = docker.clone();

                    async move { docker.overview().await }
                },
                Self::notifier(&changes, DockerChange::Overview),
            )
        };

        let swarm = {
            let docker = docker.clone();

            Cached::new(
                "swarm",
                Self::SWARM,
                move || {
                    let docker = docker.clone();

                    async move { docker.swarm().await }
                },
                Self::notifier(&changes, DockerChange::Swarm),
            )
        };

        Arc::new(Self {
            docker,
            store: Store::new(
                settings.store_url.clone(),
                settings.data_dir.clone(),
                runtime,
            ),
            containers,
            images,
            registry: Mutex::new(Arc::default()),
            overview,
            swarm,
            changes,
            containers_batch: AtomicBool::new(false),
            images_batch: AtomicBool::new(false),
            overview_batch: AtomicBool::new(false),
            swarm_batch: AtomicBool::new(false),
            is_following: AtomicBool::new(false),
        })
    }

    /// What tells what follows the changes that `change` happened.
    fn notifier(
        changes: &DockerChanges,
        change: DockerChange,
    ) -> impl Fn() + Send + Sync + 'static {
        let changes = changes.clone();

        move || changes.send(change)
    }

    /// The containers of every compose project, as kept.
    pub(crate) async fn containers(&self) -> Loaded<ComposeContainers> {
        self.containers.get().await
    }

    /// The usage of the whole host, as kept.
    pub(crate) async fn overview(&self) -> Loaded<DockerOverview> {
        self.overview.get().await
    }

    /// The swarm as this node sees it, as kept.
    pub(crate) async fn swarm(&self) -> Loaded<SwarmView> {
        self.swarm.get().await
    }

    /// The client of the daemon.
    pub(crate) fn docker(&self) -> &Docker {
        &self.docker
    }

    /// Reads the swarm again after a change this server made, and resolves once the cache holds it: a page that reads
    /// it then is served the change. A failure keeps the last swarm, which the page is served while it may be.
    pub(crate) async fn settle_swarm(&self) {
        let _ = self.read_swarm_again().await;
    }

    /// Reads the swarm again as [`settle_swarm`](Self::settle_swarm) does, for a caller that must not decide on a swarm
    /// read before the call.
    ///
    /// # Errors
    ///
    /// The failure of that read, or of the last one while the wait after it runs: the swarm kept was read before.
    pub(crate) async fn read_swarm_again(&self) -> Result<(), Arc<LoadError>> {
        self.swarm.reload().await
    }

    /// What the registries served at the image checks, by the last one for each reference.
    pub(crate) fn registry_digests(&self) -> Arc<RegistryDigests> {
        Arc::clone(&self.registry())
    }

    /// Keeps what the registries served at an image check: the next read of the apps says which have an update.
    pub(crate) fn keep_registry_digests(&self, digests: RegistryDigests) {
        *self.registry() = Arc::new(digests);
    }

    /// The installed `apps` that one of `containers` runs an image of that the registry has moved past, at the last
    /// image checks: none before the first, nor while the images cannot be read, as the update badge must not fail a
    /// page.
    pub(crate) async fn outdated(
        &self,
        containers: &ComposeContainers,
        apps: &[StoreApp],
    ) -> BTreeSet<String> {
        let registry = self.registry_digests();

        if registry.is_empty() {
            return BTreeSet::new();
        }

        // The cache logs a failed read.
        let Ok(digests) = self.images.get().await else {
            return BTreeSet::new();
        };

        registry.outdated(&Self::registry_images(containers, apps, &digests))
    }

    /// The images that the containers of the installed `apps` run, of `digests`, each app given with the services its
    /// `compose.yml` builds.
    pub(crate) fn registry_images(
        containers: &ComposeContainers,
        apps: &[StoreApp],
        digests: &ImageDigests,
    ) -> Vec<RunningImage> {
        let installed = apps
            .iter()
            .filter(|app| app.installed)
            .map(|app| (app.id.as_str(), app.built_services.as_slice()));

        containers.running_images(installed, digests)
    }

    /// What the registries served at the image checks, whatever a panic left it: it is replaced whole.
    fn registry(&self) -> std::sync::MutexGuard<'_, Arc<RegistryDigests>> {
        self.registry.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reads the containers again after a change this server made, as a compose command, and resolves once the cache
    /// holds what the daemon runs since: a page that reads them then reads the new state. The overview is left to
    /// the events, as it lists every image, container and volume of the host. Readers keep what is kept meanwhile.
    pub(crate) async fn settle(&self) {
        // A failure keeps the last containers, which the cache logs and serves while they may be.
        let _ = self.containers.reload().await;
    }

    /// Keeps what the cache holds warm, read from now as a page would, and follows the daemon's events, which reload
    /// what they make stale, until the server stops; once, however many times it is called. When the daemon refuses
    /// its events for good, as with a 403, the reads keep each value as fresh as its policy says.
    pub(crate) fn follow(self: &Arc<Self>) {
        if self.is_following.swap(true, Ordering::SeqCst) {
            return;
        }

        Self::keep_warm(&self.containers, Self::CONTAINERS.fresh);
        Self::keep_warm(&self.images, Self::CONTAINERS.fresh);
        Self::keep_warm(&self.overview, Self::OVERVIEW.fresh);
        Self::keep_warm(&self.swarm, Self::SWARM_WARM);

        let this = Arc::clone(self);

        tokio::spawn(async move {
            let mut events = std::pin::pin!(this.docker.events());

            while let Some(change) = events.next().await {
                match change {
                    Ok(change) => this.schedule(change),
                    Err(error) => tracing::error!(
                        error = %Failure::chain(&error),
                        "the Docker events are no longer followed: what the server keeps of the daemon is reloaded \
                         as it goes stale"
                    ),
                }
            }
        });
    }

    /// Reads `cached` every `period` from now until the server stops, the first at once, as a page would: it is loaded
    /// at the start, and reloaded behind its readers as it goes stale, the daemon left alone during the wait after a
    /// failure. A page then never waits on the daemon for it, at the server's start or after a quiet spell. The cache
    /// logs a failure.
    fn keep_warm<T: PartialEq + Send + Sync + 'static>(cached: &Arc<Cached<T>>, period: Duration) {
        let cached = Arc::clone(cached);

        tokio::spawn(async move {
            let mut ticks = tokio::time::interval(period);

            ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);

            loop {
                ticks.tick().await;
                drop(cached.get().await);
            }
        });
    }

    /// Reloads what `change` makes stale once its batch ends, opening one unless it is open.
    fn schedule(self: &Arc<Self>, change: hangar_core::DockerChange) {
        let this = Arc::clone(self);

        match change {
            hangar_core::DockerChange::Containers => {
                Self::batch(&self.containers_batch, Self::CONTAINERS_BATCH, move || {
                    this.containers_batch.store(false, Ordering::SeqCst);
                    this.containers.refresh();
                });
            }
            hangar_core::DockerChange::Overview => {
                Self::batch(&self.overview_batch, Self::OVERVIEW_BATCH, move || {
                    this.overview_batch.store(false, Ordering::SeqCst);
                    this.overview.refresh();
                });
            }
            hangar_core::DockerChange::Images => {
                Self::batch(&self.images_batch, Self::CONTAINERS_BATCH, move || {
                    this.images_batch.store(false, Ordering::SeqCst);
                    this.images.refresh();
                });
            }
            hangar_core::DockerChange::Swarm => {
                Self::batch(&self.swarm_batch, Self::CONTAINERS_BATCH, move || {
                    this.swarm_batch.store(false, Ordering::SeqCst);
                    this.swarm.refresh();
                });
            }
        }
    }

    /// Calls `end` once `window` has passed, unless `open` says a batch is open already, which it then joins.
    fn batch(open: &AtomicBool, window: Duration, end: impl FnOnce() + Send + 'static) {
        if open.swap(true, Ordering::SeqCst) {
            return;
        }

        tokio::spawn(async move {
            tokio::time::sleep(window).await;
            end();
        });
    }

    /// The changes from now on.
    pub(crate) fn subscribe(&self) -> broadcast::Receiver<DockerChange> {
        self.changes.subscribe()
    }
}

/// What changed of what the server keeps of Docker, for what follows it in the server, as the stats feed, which reads
/// the installed containers again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DockerChange {
    /// The containers, their images, or which apps are installed.
    Containers,
    /// The usage of the whole host.
    Overview,
    /// The swarm.
    Swarm,
}

/// What changed of what the server keeps of Docker, for what follows it in the server: sent by the cache, and by the
/// store when what is installed changed. Its clones send to the same followers.
#[derive(Debug, Clone)]
pub(crate) struct DockerChanges(broadcast::Sender<DockerChange>);

impl DockerChanges {
    /// How many changes a follower that reads slowly may fall behind before it reads everything again.
    const BACKLOG: usize = 16;

    pub(crate) fn new() -> Self {
        Self(broadcast::channel(Self::BACKLOG).0)
    }

    /// Tells what follows the changes that `change` happened.
    pub(crate) fn send(&self, change: DockerChange) {
        // An error says nothing follows the changes, which is no failure.
        let _ = self.0.send(change);
    }

    fn subscribe(&self) -> broadcast::Receiver<DockerChange> {
        self.0.subscribe()
    }
}
