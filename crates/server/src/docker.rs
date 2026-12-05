//! Docker, read through quoll-cache, kept warm from the server's start and fresh by the daemon's events: the
//! containers of the compose projects, which the projects and each project's detail are made of, the registry digests
//! of the images on the host, the usage of the whole host, and the swarm. What the registries served at the last image
//! check tells which apps have an update. A page reads its route again every so often, and after the server's own
//! commands, and a follow stream tells it of each change. The logs and the stats are streams of the daemon's, never
//! kept.

mod routes;
mod stats;
mod views;

pub(crate) use views::ContainersView;

use std::collections::BTreeSet;
use std::error::Error as StdError;
use std::sync::{Arc, Mutex, Once, PoisonError};
use std::time::Duration;

use futures::StreamExt;
use hangar_core::{
    ComposeContainers, Docker, DockerOverview, ImageDigests, RegistryDigests, RunningImage,
    StoreApp, SwarmView,
};
use quoll_cache::{Cache, Changes, Error, Policy, Refresh};
use tokio::sync::broadcast;

use crate::changes::{Served, images_version};
use crate::failure::Failure;
use crate::store_files::StoreFiles;

/// What the Docker routes run on: the client of the daemon, the store's files, which say what is installed, what is
/// kept of the daemon, and what the registries served at the last image check. Shared: `App` holds it in an `Arc`. The
/// caches stay private: the routes read them and settle them, and nothing else may invalidate or reload them. Each
/// keeps its value in an `Arc`, which a read clones.
#[derive(Debug)]
pub(crate) struct DockerState {
    docker: Docker,
    /// The store's files, as the server keeps them.
    files: StoreFiles,
    containers: Cache<Arc<ComposeContainers>>,
    /// The registry digests of the images on the host, which the containers' are read in.
    images: Cache<Arc<ImageDigests>>,
    /// What the registries served at the last image check; none before the first.
    registry: Mutex<Arc<RegistryDigests>>,
    overview: Cache<Arc<DockerOverview>>,
    /// The swarm as this node sees it.
    swarm: Cache<Arc<SwarmView>>,
    changes: DockerChanges,
    /// Run once, by the first [`follow`](DockerState::follow).
    followed: Once,
}

impl DockerState {
    /// How long the containers and the images are kept, warm: the events reload them, and this is the net for a change
    /// they missed. Reloaded 54 s after each load ends; after a failure, 2 s later, doubled up to 60 s.
    const CONTAINERS: Policy = Policy::fresh(Self::CONTAINERS_FRESH)
        .stale(Duration::from_secs(120))
        .warm();

    /// How long the overview is kept, warm: it lists every image, container and volume of the host. Reloaded 270 s after
    /// each load ends; after a failure, 2 s later, doubled up to 300 s.
    const OVERVIEW: Policy = Policy::fresh(Self::OVERVIEW_FRESH)
        .stale(Duration::from_secs(3600))
        .warm();

    /// How long the swarm is kept: fresh shortly, as the daemon sends no event for a task, and only time moves their
    /// counts, then stale for ever, so that a page that comes back after a quiet spell is served the last view at once.
    /// It is not warm: the page reads it again at this pace, and a read past `fresh` reloads it behind its reader. After
    /// a failure, a stale read starts no reload for 2 s, doubled up to 10 s.
    const SWARM: Policy = Policy::fresh(Self::SWARM_FRESH).stale(Duration::MAX);

    /// How long the containers and the images are fresh.
    const CONTAINERS_FRESH: Duration = Duration::from_secs(60);

    /// How long the overview is fresh.
    const OVERVIEW_FRESH: Duration = Duration::from_secs(300);

    /// How long the swarm is fresh.
    const SWARM_FRESH: Duration = Duration::from_secs(10);

    /// How long a settle waits for its load: a daemon that hangs holds a command's next step that long at most, well
    /// under the 1.5 minutes or so a hung load takes to fail, three attempts of the client's deadline of 30 s and the
    /// waits between them, and the page reads what is kept until the load ends.
    const SETTLE: Duration = Duration::from_secs(5);

    /// How long the events of the containers, the images and the swarm gather before one reload: the first opens the
    /// window, which the others join, so that a steady trickle cannot put the reload off as a debounce would.
    const BURST: Duration = Duration::from_millis(250);

    /// How long the events of the overview gather: its reload reads the daemon's info and lists every image, container
    /// and volume, and its window takes a whole `compose up`.
    const OVERVIEW_BURST: Duration = Duration::from_secs(2);

    /// The state of `docker`, the store's `files` telling what is installed, and what changes sent to what follows them
    /// in the server. Nothing is read before a read, or [`follow`](Self::follow).
    pub(crate) fn new(files: StoreFiles, docker: Docker, changes: DockerChanges) -> Arc<Self> {
        let values = Cache::builder().source(&docker);

        Arc::new(Self {
            containers: values.expire_after(Self::CONTAINERS).build(
                |docker: Docker, _| async move {
                    LoadFailed::named("containers", docker.containers().await)
                },
            ),
            images: values
                .expire_after(Self::CONTAINERS)
                .build(|docker: Docker, _| async move {
                    LoadFailed::named("images", docker.image_digests().await)
                }),
            overview: values
                .expire_after(Self::OVERVIEW)
                .build(|docker: Docker, _| async move {
                    LoadFailed::named("overview", docker.overview().await)
                }),
            swarm: values
                .expire_after(Self::SWARM)
                .build(|docker: Docker, _| async move {
                    LoadFailed::named("swarm", docker.swarm().await)
                }),
            docker,
            files,
            registry: Mutex::new(Arc::default()),
            changes,
            followed: Once::new(),
        })
    }

    /// The containers of every compose project, as kept.
    pub(crate) async fn containers(&self) -> Result<Arc<ComposeContainers>, Error> {
        self.containers.get().await
    }

    /// The usage of the whole host, as kept.
    pub(crate) async fn overview(&self) -> Result<Arc<DockerOverview>, Error> {
        self.overview.get().await
    }

    /// The swarm as this node sees it, as kept.
    pub(crate) async fn swarm(&self) -> Result<Arc<SwarmView>, Error> {
        self.swarm.get().await
    }

    /// The client of the daemon.
    pub(crate) fn docker(&self) -> &Docker {
        &self.docker
    }

    /// Reads the containers again after a change this server made, as a compose command, and resolves once the cache
    /// holds what the daemon runs since: a page that reads them then reads the new state. The overview is left to the
    /// events, as it lists every image, container and volume of the host. Readers keep what is kept meanwhile. It
    /// resolves after [`SETTLE`](Self::SETTLE) at most, whatever the daemon does.
    pub(crate) async fn settle(&self) {
        Self::settled("containers", self.containers.refresh()).await;
    }

    /// Reads the swarm again after a change this server made, and resolves once the cache holds it: a page that reads
    /// it then is served the change. It resolves after [`SETTLE`](Self::SETTLE) at most, as [`settle`](Self::settle).
    pub(crate) async fn settle_swarm(&self) {
        Self::settled("swarm", self.swarm.refresh()).await;
    }

    /// Once `refresh`, the load of `value` after a change, has ended, or [`SETTLE`](Self::SETTLE) has passed: the load
    /// goes on past it, and keeps what it reads. A failure is logged here, as the cache logs none that a caller awaits.
    async fn settled<V: Clone + Send + Sync + 'static>(value: &'static str, refresh: Refresh<V>) {
        match tokio::time::timeout(Self::SETTLE, refresh).await {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => tracing::warn!(
                value,
                error = %Failure::chain(&error),
                "a value of the Docker daemon could not be read again after a change: its page reads what is kept"
            ),
            // At debug: a healthy daemon may take that long on a large host, and its events follow.
            Err(_) => tracing::debug!(
                value,
                wait = ?Self::SETTLE,
                "a value of the Docker daemon was not read again in time after a change: its page reads what is \
                 kept until the load ends"
            ),
        }
    }

    /// What the registries served at the image checks, by the last one for each reference.
    pub(crate) fn registry_digests(&self) -> Arc<RegistryDigests> {
        Arc::clone(&self.registry())
    }

    /// Keeps what the registries served at an image check, and tells it as [`DockerChange::Images`] when it serves other
    /// digests: the next read of the apps says which have an update. A check that finds the same digests tells nothing,
    /// as no read changes.
    pub(crate) fn keep_registry_digests(&self, digests: RegistryDigests) {
        let has_changed = {
            let mut registry = self.registry();
            let has_changed = !registry.served().eq(digests.served());

            *registry = Arc::new(digests);
            has_changed
        };

        if has_changed {
            self.changes.send(DockerChange::Images);
        }
    }

    /// Tells what follows the changes of what the server keeps of Docker that `change` happened, as a compose batch
    /// that starts or ends.
    pub(crate) fn changed(&self, change: DockerChange) {
        self.changes.send(change);
    }

    /// Follows the containers: their state, then each change, and their failures.
    pub(crate) fn containers_changes(&self) -> Changes<Arc<ComposeContainers>> {
        self.containers.changes()
    }

    /// Follows the registry digests of the images on the host: their state, then each change, and their failures.
    pub(crate) fn images_changes(&self) -> Changes<Arc<ImageDigests>> {
        self.images.changes()
    }

    /// Follows the usage of the whole host: its state, then each change, and its failures.
    pub(crate) fn overview_changes(&self) -> Changes<Arc<DockerOverview>> {
        self.overview.changes()
    }

    /// Follows the swarm, which keeps it reloaded at 9/10 of its fresh while the [`Changes`] lives: its state, then
    /// each change, and its failures.
    pub(crate) fn swarm_changes(&self) -> Changes<Arc<SwarmView>> {
        self.swarm.changes()
    }

    /// The images as a read is served them, with what the registries served at the last image checks: none while they
    /// cannot be read or not in time, as the update badge must not fail a page.
    pub(crate) async fn images_view(&self) -> ImagesView {
        let registry = self.registry_digests();

        // A view that takes no digest does not wait for the images.
        if !ImagesView::takes_digests(&registry) {
            return ImagesView::of(None, registry);
        }

        // Bounded, as the images may never have been loaded: a page's read is not held by a load until the deadline.
        match tokio::time::timeout(Self::SETTLE, self.images.get()).await {
            Ok(served) => ImagesView::of(Some(&served), registry),
            Err(_) => {
                tracing::debug!(
                    value = "images",
                    wait = ?Self::SETTLE,
                    "the images were not read in time: no app shows an update until they load"
                );

                ImagesView::of(None, registry)
            }
        }
    }

    /// Reads the images again, as an event of the daemon does.
    #[cfg(test)]
    pub(crate) async fn reload_images(&self) {
        // A failure is a state the test reads.
        let _ = self.images.refresh().await;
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

    /// Loads every value now, which keeps the warm ones warm from then on, tells what follows the containers when a
    /// reload changes them, and follows the daemon's events, which reload what they make stale, until the server stops;
    /// once, however many times it is called. A warm value whose first load fails is tried again by the cache, at the
    /// end of its wait, until it keeps one: when the daemon refuses its events for good, as with a 403, the values are
    /// still loaded, then kept warm. The swarm, read by its readers, the events and the follow streams that show it, is
    /// loaded once.
    pub(crate) fn follow(self: &Arc<Self>) {
        self.followed.call_once(|| {
            drop(self.containers.refresh());
            drop(self.images.refresh());
            drop(self.overview.refresh());
            // Read by its readers, the events and the streams that follow it: loaded once here, with no retry.
            drop(self.swarm.refresh());
            tokio::spawn(Self::tell(self.containers.changes(), self.changes.clone()));
            tokio::spawn(Arc::clone(self).events());
        });
    }

    /// Tells `changes` of the containers first served, then each time a load serves containers that differ from the
    /// ones before, and once at the first success after a failure that left none served, until they are gone. A
    /// failure is told nothing: it changes no container.
    async fn tell(mut containers: Changes<Arc<ComposeContainers>>, changes: DockerChanges) {
        while let Some(next) = containers.next().await {
            if next.is_ok() {
                changes.send(DockerChange::Containers);
            }
        }
    }

    /// Reloads what each event of the daemon makes stale, once its burst ends.
    async fn events(self: Arc<Self>) {
        let mut events = std::pin::pin!(self.docker.events());

        while let Some(change) = events.next().await {
            match change {
                Ok(hangar_core::DockerChange::Containers) => {
                    self.containers.refresh_after(Self::BURST);
                }
                Ok(hangar_core::DockerChange::Images) => self.images.refresh_after(Self::BURST),
                Ok(hangar_core::DockerChange::Overview) => {
                    self.overview.refresh_after(Self::OVERVIEW_BURST);
                }
                Ok(hangar_core::DockerChange::Swarm) => self.swarm.refresh_after(Self::BURST),
                Err(error) => tracing::error!(
                    error = %Failure::chain(&error),
                    "the Docker events are no longer followed: the containers, the images and the overview are \
                     still reloaded before they go stale, and the swarm by its readers alone"
                ),
            }
        }
    }

    /// The changes from now on.
    pub(crate) fn subscribe(&self) -> broadcast::Receiver<DockerChange> {
        self.changes.subscribe()
    }
}

/// What a read of [`Shown::Images`](hangar_api::Shown::Images) is made of: the image digests as a read is served them,
/// none when they are not served or not read in time, and what the registries served at the last image checks. The
/// reads and the follow stream both build it with [`of`](Self::of), and it never fails, as the update badge must not
/// fail a page.
#[derive(Debug)]
pub(crate) struct ImagesView {
    digests: Option<Arc<ImageDigests>>,
    registry: Arc<RegistryDigests>,
}

impl ImagesView {
    /// The view of the `images` as a read is served them, `None` when they were not read, with the digests the
    /// `registry` served: a failure serves no digest, and nor does a `registry` that takes none, as `takes_digests` says.
    pub(crate) fn of(
        images: Option<&Served<Arc<ImageDigests>>>,
        registry: Arc<RegistryDigests>,
    ) -> Self {
        Self {
            digests: images
                .filter(|_| Self::takes_digests(&registry))
                .and_then(|served| served.as_ref().ok())
                .cloned(),
            registry,
        }
    }

    /// Whether a view takes the image digests with what the `registry` served: not before the first image check, as no
    /// app shows an update then.
    fn takes_digests(registry: &RegistryDigests) -> bool {
        !registry.is_empty()
    }

    /// The version a read of it lists.
    pub(crate) fn version(&self) -> String {
        images_version(self.digests.as_deref(), &self.registry)
    }

    /// The installed `apps` that one of `containers` runs an image of that the registry has moved past: none before the
    /// first image check, or without the digests.
    pub(crate) fn outdated(
        &self,
        containers: &ComposeContainers,
        apps: &[StoreApp],
    ) -> BTreeSet<String> {
        match &self.digests {
            Some(digests) => self
                .registry
                .outdated(&DockerState::registry_images(containers, apps, digests)),
            None => BTreeSet::new(),
        }
    }
}

/// A failed load of one of the values kept, named: the cache's own log of a failure no reader waits for, and the
/// error of one a reader waits for, say which value failed, even when its error says nothing of it.
#[derive(Debug, thiserror::Error)]
#[error("the {value} could not be loaded from the Docker daemon")]
pub(crate) struct LoadFailed<E> {
    /// What was loaded.
    value: &'static str,
    /// Why it failed.
    #[source]
    error: E,
}

impl<E: StdError + Send + Sync + 'static> LoadFailed<E> {
    /// The value `loaded` gives, in an `Arc`, or its error named `value`.
    fn named<T>(value: &'static str, loaded: Result<T, E>) -> Result<Arc<T>, Self> {
        loaded.map(Arc::new).map_err(|error| Self { value, error })
    }

    /// Why the load failed.
    pub(crate) fn error(&self) -> &E {
        &self.error
    }
}

/// What changed of what the server keeps of Docker, for what follows it in the server: the stats feed, which reads
/// the installed containers again, and the follow streams of the pages, which take the images and the batches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DockerChange {
    /// The containers, or which apps are installed.
    Containers,
    /// What the registries served at an image check.
    Images,
    /// The compose batches: one started or ended.
    Batches,
}

/// What changed of what the server keeps of Docker, for what follows it in the server: sent when a load changes the
/// containers, by the store when what is installed changed, at an image check's end, and as a compose batch starts or
/// ends. Its clones send to the same followers.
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

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use axum::Json;
    use axum::extract::State;
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use axum::routing::get;
    use futures::{FutureExt, StreamExt};
    use hangar_api::{Change, Shown};
    use hangar_core::{
        ComposeContainers, ContainerState, Docker, RegistryDigests, RunningImage, Runtime,
    };
    use serde_json::{Value, json};
    use tokio::sync::Notify;
    use tokio::sync::broadcast::error::TryRecvError;

    use super::{DockerChange, DockerChanges, DockerState, ImagesView};
    use crate::Settings;
    use crate::changes::{containers_version, images_version};
    use crate::store_files::StoreFiles;

    /// The compose containers a fake daemon lists, which the test changes: `alpha`'s, in its state, `null` for a
    /// daemon that fails, or `"hang"` for one that never answers.
    type Containers = Arc<Mutex<Value>>;

    /// The list entry of `alpha`'s container, in `state`.
    fn alpha(state: &str) -> Value {
        json!([{
            "Id": "a".repeat(64),
            "Names": ["/alpha-web-1"],
            "Image": "nginx:alpine",
            "ImageID": "sha256:nginx",
            "State": state,
            "Status": "Up 2 minutes",
            "Labels": {
                "com.docker.compose.project": "alpha",
                "com.docker.compose.service": "web",
                "com.docker.compose.container-number": "1",
            },
        }])
    }

    /// The state of a server on a daemon served on port 0 that lists `containers`, with the data directory `dir`.
    async fn state(dir: &tempfile::TempDir, containers: &Containers) -> Arc<DockerState> {
        state_asked(dir, containers, Arc::default()).await
    }

    /// [`state`], the daemon notifying `images_asked` when it is asked its images, which it never lists.
    async fn state_asked(
        dir: &tempfile::TempDir,
        containers: &Containers,
        images_asked: Arc<Notify>,
    ) -> Arc<DockerState> {
        let router = axum::Router::new()
            .route(
                "/v1.44/containers/json",
                get(|State(containers): State<Containers>| async move {
                    let containers = containers
                        .lock()
                        .expect("no test panics with the lock")
                        .clone();

                    if containers.is_null() {
                        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
                    }

                    if containers == "hang" {
                        std::future::pending::<()>().await;
                    }

                    Json(containers).into_response()
                }),
            )
            .route(
                "/v1.44/containers/{id}/json",
                get(|| async { Json(json!({ "RestartCount": 0 })) }),
            )
            // A daemon that never lists its images.
            .route(
                "/v1.44/images/json",
                get(move || {
                    images_asked.notify_one();

                    std::future::pending::<()>()
                }),
            )
            .with_state(Arc::clone(containers));
        let url = quoll::test::spawn(router).await;
        let docker = Docker::with_host(&url.replace("http://", "tcp://")).expect("a client");
        let data = dir.path().to_str().expect("UTF-8").to_owned();
        let settings = Settings::read(|name| match name {
            "HANGAR_DATA_DIR" => Some(data.clone()),
            "HANGAR_STORE_URL" => Some("https://example.com/store.git".to_owned()),
            "DOMAIN" => Some("example.com".to_owned()),
            "HANGAR_URL" => Some("https://hangar.example.com".to_owned()),
            "HANGAR_SECRET" => Some("0123456789abcdef0123456789abcdef".to_owned()),
            _ => None,
        })
        .expect("the settings are valid");

        DockerState::new(
            StoreFiles::of(&settings, Runtime::new()),
            docker,
            DockerChanges::new(),
        )
    }

    /// The state of `alpha`'s container, as kept.
    async fn alpha_state(state: &DockerState) -> ContainerState {
        let containers = state.containers().await.expect("the containers");

        containers.as_slice()[0].state
    }

    #[tokio::test]
    async fn settles_with_the_containers_the_daemon_runs_since() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let containers = Arc::new(Mutex::new(alpha("running")));
        let state = state(&dir, &containers).await;

        assert_eq!(alpha_state(&state).await, ContainerState::Running);

        *containers.lock().expect("no test panics with the lock") = alpha("exited");

        assert_eq!(
            alpha_state(&state).await,
            ContainerState::Running,
            "kept while fresh"
        );

        state.settle().await;

        assert_eq!(alpha_state(&state).await, ContainerState::Exited);
    }

    #[tokio::test]
    async fn names_the_value_whose_load_failed_before_the_daemon_s_error() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let containers = Arc::new(Mutex::new(Value::Null));
        let state = state(&dir, &containers).await;
        let error = state.containers().await.expect_err("the daemon fails");
        let chain = crate::failure::Failure::chain(&error);

        assert!(
            chain.starts_with("the containers could not be loaded from the Docker daemon: "),
            "{chain}"
        );
        assert!(chain.len() > "the containers could not be loaded from the Docker daemon: ".len());
    }

    #[tokio::test(start_paused = true)]
    async fn settles_within_its_bound_each_time_while_the_daemon_hangs() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let containers = Arc::new(Mutex::new(Value::from("hang")));
        let state = state(&dir, &containers).await;
        let started = tokio::time::Instant::now();

        // As a compose batch of three apps settles after each, or an update after each app it brings up again: the
        // load of the first still runs, which the next ones queue after.
        for _ in 0..3 {
            state.settle().await;
        }

        // A load that hangs fails after the client's three attempts of 30 s: each settle would wait for one.
        assert!(
            started.elapsed() <= 3 * DockerState::SETTLE,
            "{:?}",
            started.elapsed()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn shows_no_update_within_a_settle_s_wait_while_the_images_hang() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let containers = Arc::new(Mutex::new(alpha("running")));
        let state = state(&dir, &containers).await;
        let kept = state.containers().await.expect("the containers");

        state.keep_registry_digests(
            [("nginx:alpine".to_owned(), "sha256:new".to_owned())]
                .into_iter()
                .collect(),
        );

        let started = tokio::time::Instant::now();

        // As a page's projects() and project() read it, twice: the images' load runs on behind.
        for _ in 0..2 {
            assert!(state.images_view().await.outdated(&kept, &[]).is_empty());
        }

        // A load that hangs fails after the client's three attempts of 30 s: each read would wait for it.
        assert!(
            started.elapsed() <= 2 * DockerState::SETTLE,
            "{:?}",
            started.elapsed()
        );
    }

    #[tokio::test]
    async fn tells_the_containers_at_the_version_of_the_apps_the_reads_serve_before_one_read_whole()
    {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let config = dir.path().join("app-store/config");

        // A cloned store whose `hangar.yml` is empty, as while a pull writes it: the reads serve what the core gives.
        std::fs::create_dir_all(dir.path().join("app-store/.git")).expect("created");
        std::fs::create_dir_all(&config).expect("created");
        std::fs::write(config.join("hangar.yml"), "").expect("written");

        let containers = Arc::new(Mutex::new(alpha("running")));
        let state = state(&dir, &containers).await;
        let mut told =
            crate::changes::containers_told(state.containers_changes(), state.files.apps_changes());
        let change = told.next().await.expect("the state");
        let read = state.projects().await.expect("the apps");

        assert!(!change.failing);
        assert_eq!(
            change.version.as_deref(),
            read.version(&Shown::Containers),
            "the version of the apps the read served"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_read_of_the_projects_hashes_the_values_it_served_not_those_kept_after() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let alpha_dir = dir.path().join("app-store/store/alpha");

        std::fs::create_dir_all(&alpha_dir).expect("created");
        std::fs::write(
            alpha_dir.join("compose.yml"),
            "services:\n  web:\n    image: nginx:alpine\n",
        )
        .expect("written");
        std::fs::create_dir_all(dir.path().join("app-installed")).expect("created");
        std::os::unix::fs::symlink(&alpha_dir, dir.path().join("app-installed/alpha"))
            .expect("linked");

        let containers = Arc::new(Mutex::new(alpha("running")));
        let images_asked = Arc::new(Notify::new());
        let state = state_asked(&dir, &containers, Arc::clone(&images_asked)).await;
        let served = state.containers().await.expect("the containers");
        let registry: RegistryDigests = [("nginx:alpine".to_owned(), "sha256:new".to_owned())]
            .into_iter()
            .collect();

        state.keep_registry_digests(registry.clone());

        // The read waits for the images, which the daemon never lists, a settle's wait at most.
        let read = tokio::spawn({
            let state = Arc::clone(&state);

            async move { state.projects().await }
        });

        // Asked once the read took the containers and the registry's digests.
        images_asked.notified().await;
        *containers.lock().expect("no test panics with the lock") = alpha("exited");
        state.settle().await;
        state.keep_registry_digests(
            [("nginx:alpine".to_owned(), "sha256:newer".to_owned())]
                .into_iter()
                .collect(),
        );

        let read = read.await.expect("no read panics").expect("the apps");
        let apps = state.files.apps().await.expect("the apps");
        let version = |containers: &ComposeContainers| {
            containers_version(containers, &apps.installed(), &apps.config.categories)
        };
        let kept = state.containers().await.expect("the containers");

        assert_eq!(read.value[0].running_count, 1, "the containers it read");
        assert_ne!(kept, served, "reloaded with a change meanwhile");
        assert_eq!(
            read.version(&Shown::Containers),
            Some(version(&served).as_str())
        );
        assert_ne!(
            read.version(&Shown::Containers),
            Some(version(&kept).as_str())
        );
        assert_eq!(
            read.version(&Shown::Images),
            Some(images_version(None, &registry).as_str()),
            "the registry's digests it read, and no image in time"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn tells_a_load_that_changes_the_containers_once_and_one_that_keeps_them_or_fails_never()
    {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let containers = Arc::new(Mutex::new(alpha("running")));
        let state = state(&dir, &containers).await;
        let mut told = state.subscribe();

        tokio::spawn(DockerState::tell(
            state.containers.changes(),
            state.changes.clone(),
        ));

        // The state first, once loaded.
        state.settle().await;
        assert_eq!(told.recv().await, Ok(DockerChange::Containers));

        state.settle().await;
        // A paused clock moves only once every task waits: the follower has seen the load by then.
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(
            told.try_recv(),
            Err(TryRecvError::Empty),
            "the same containers"
        );

        *containers.lock().expect("no test panics with the lock") = alpha("exited");
        state.settle().await;
        assert_eq!(told.recv().await, Ok(DockerChange::Containers));
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(told.try_recv(), Err(TryRecvError::Empty), "told once");

        *containers.lock().expect("no test panics with the lock") = Value::Null;
        state.settle().await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(
            told.try_recv(),
            Err(TryRecvError::Empty),
            "a failure changes none"
        );
    }

    #[tokio::test]
    async fn tells_an_image_check_that_finds_the_same_digests_nothing() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let containers = Arc::new(Mutex::new(alpha("running")));
        let state = state(&dir, &containers).await;
        let mut told = state.subscribe();
        let running = [RunningImage {
            project: "alpha".to_owned(),
            service: "web".to_owned(),
            image: "nginx:alpine".to_owned(),
            image_id: "sha256:config".to_owned(),
            digests: Vec::new(),
            is_built_here: false,
        }];
        let answered = |digest: &str| -> RegistryDigests {
            [("nginx:alpine".to_owned(), digest.to_owned())]
                .into_iter()
                .collect()
        };
        let first = RegistryDigests::default().refreshed(answered("sha256:new"), &running);
        let again = first.refreshed(answered("sha256:new"), &running);
        let newer = again.refreshed(answered("sha256:newer"), &running);

        assert_ne!(first, again, "another check, of the same digests");

        state.keep_registry_digests(first);
        assert_eq!(told.try_recv(), Ok(DockerChange::Images));

        let version = || ImagesView::of(None, state.registry_digests()).version();
        let first_version = version();

        state.keep_registry_digests(again);
        assert_eq!(told.try_recv(), Err(TryRecvError::Empty), "nothing told");
        assert_eq!(version(), first_version, "the same version");

        state.keep_registry_digests(newer);
        assert_eq!(told.try_recv(), Ok(DockerChange::Images));
        assert_ne!(version(), first_version);
    }

    /// Links `id`, an app of the store of `dir`, as installed, or unlinks it.
    fn link(dir: &tempfile::TempDir, id: &str, linked: bool) {
        let link = dir.path().join("app-installed").join(id);

        if linked {
            std::os::unix::fs::symlink(dir.path().join("app-store/store").join(id), &link)
                .expect("linked");
        } else {
            std::fs::remove_file(&link).expect("unlinked");
        }
    }

    /// Writes `hangar.yml` of the store of `dir` as `text`, or removes it.
    fn write_config(dir: &tempfile::TempDir, text: Option<&str>) {
        let file = dir.path().join("app-store/config/hangar.yml");

        match text {
            Some(text) => std::fs::write(file, text).expect("written"),
            None => std::fs::remove_file(file).expect("removed"),
        }
    }

    /// What `told` tells at once, the last of it in `last`: once the store's values are reloaded, what a follower is
    /// told of them is ready.
    fn told_at_once(told: &mut crate::changes::Told, last: &mut Option<Change>) {
        while let Some(Some(change)) = told.next().now_or_never() {
            *last = Some(change);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn tells_the_containers_at_the_version_of_the_next_read_through_every_state_of_hangar_yml()
     {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let store = dir.path().join("app-store");

        // A cloned store with no `hangar.yml`, two apps in `store/`, none installed.
        std::fs::create_dir_all(store.join(".git")).expect("created");
        std::fs::create_dir_all(store.join("config")).expect("created");
        std::fs::create_dir_all(dir.path().join("app-installed")).expect("created");

        for id in ["alpha", "beta"] {
            std::fs::create_dir_all(store.join("store").join(id)).expect("created");
            std::fs::write(
                store.join("store").join(id).join("compose.yml"),
                "services:\n  web:\n    image: nginx:alpine\n",
            )
            .expect("written");
        }

        let containers = Arc::new(Mutex::new(alpha("running")));
        let state = state(&dir, &containers).await;
        let mut told =
            crate::changes::containers_told(state.containers_changes(), state.files.apps_changes());
        let mut last = Some(told.next().await.expect("the state"));
        let whole = "categories:\n  - { name: Media, color: blue, stacks: [alpha, beta] }\n";
        let edited = "categories:\n  - { name: Films, color: blue, stacks: [alpha, beta] }\n";
        let invalid = "categories: [";
        // Each step, what it changes, and the apps the next read lists: a read and the stream are checked at each.
        type Step = (
            &'static str,
            Box<dyn Fn(&tempfile::TempDir)>,
            &'static [&'static str],
        );
        let steps: Vec<Step> = vec![
            ("0 not there, opened", Box::new(|_| {}), &[]),
            (
                "1 not there, alpha installed",
                Box::new(|dir| link(dir, "alpha", true)),
                &["alpha"],
            ),
            (
                "2 not there, alpha uninstalled",
                Box::new(|dir| link(dir, "alpha", false)),
                &[],
            ),
            (
                "3 empty, alpha installed",
                Box::new(|dir| {
                    write_config(dir, Some(""));
                    link(dir, "alpha", true);
                }),
                &["alpha"],
            ),
            (
                "4 empty, beta installed",
                Box::new(|dir| link(dir, "beta", true)),
                &["alpha", "beta"],
            ),
            (
                "5 invalid, never whole",
                Box::new(move |dir| write_config(dir, Some(invalid))),
                &["alpha", "beta"],
            ),
            (
                "6 whole",
                Box::new(move |dir| write_config(dir, Some(whole))),
                &["alpha", "beta"],
            ),
            (
                "7 whole, beta uninstalled",
                Box::new(|dir| link(dir, "beta", false)),
                &["alpha"],
            ),
            (
                "8 empty after whole, beta installed",
                Box::new(|dir| {
                    write_config(dir, Some(""));
                    link(dir, "beta", true);
                }),
                &["alpha", "beta"],
            ),
            (
                "9 not there after whole, alpha uninstalled",
                Box::new(|dir| {
                    write_config(dir, None);
                    link(dir, "alpha", false);
                }),
                &["beta"],
            ),
            (
                "10 invalid after whole, alpha installed",
                Box::new(move |dir| {
                    write_config(dir, Some(invalid));
                    link(dir, "alpha", true);
                }),
                &["alpha", "beta"],
            ),
            (
                "11 whole again, edited",
                Box::new(move |dir| write_config(dir, Some(edited))),
                &["alpha", "beta"],
            ),
            (
                "12 whole, alpha uninstalled",
                Box::new(|dir| link(dir, "alpha", false)),
                &["beta"],
            ),
        ];
        let mut differ = Vec::new();

        for (step, change, apps) in &steps {
            change(&dir);
            state.files.changed().await;
            told_at_once(&mut told, &mut last);

            let told = last.as_ref().expect("told");
            let read = match state.projects().await {
                Ok(read) => read,
                Err(error) => {
                    differ.push(format!("{step}: the read failed, {error}"));
                    continue;
                }
            };
            let listed: Vec<&str> = read.value.iter().map(|app| app.name.as_str()).collect();

            if listed != *apps {
                differ.push(format!("{step}: listed {listed:?}, not {apps:?}"));
            }

            if told.failing || told.version.as_deref() != read.version(&Shown::Containers) {
                differ.push(format!(
                    "{step}: told {:?}, read {:?}",
                    told.version,
                    read.version(&Shown::Containers)
                ));
            }
        }

        assert!(differ.is_empty(), "{differ:#?}");
    }
}
