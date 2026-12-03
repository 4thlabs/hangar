//! The store's files as the server reads them: `hangar.yml` parsed, the variables of `.env.global`, and the store's
//! apps. Each is one value of quoll-cache, loaded at its first read and kept until it changes, which drops all three:
//! the next read loads it again. Every reader of the server takes them from here, but a decision that acts, or guards a
//! secret or an access, which reads the disk, through the `_on_disk` reads of [`StoreFiles`]: the users of `hangar.yml`
//! at each sign-in and request; the masking of a compose batch's and a swarm deploy's output, from `.env.global`; the
//! editor of `hangar.yml`, which shows the file as it is written; compose's batch, which checks the apps asked against
//! the links of `app-installed/`, what compose runs, and orders them by `hangar.yml` as it is; a backup, which runs as
//! `hangar.yml` declares it now, and the crons of the backups; the update of the apps; and an install or an uninstall,
//! which reads the app's link as it is now. The core reads the disk for the writes it makes.
//!
//! A change is seen two ways. The server says so of each write it makes, so that it reads its own writes at once.
//! A watcher of the data directory sees the writers outside it, the CLI, git, an editor over SSH, within moments: the
//! data directory itself and `app-installed/`, not recursive, and `app-store/` recursive, never `app-data/` nor
//! `app-backups/`. Either way the change is one [`StoreFiles::changed`]: the values are dropped, then the followers of
//! [`StoreFiles::changes`], the crons of the backups, told. As a net for an event lost, or a watcher that does not
//! start, each value is fresh for 10 minutes.

use std::collections::BTreeMap;
use std::error::Error as StdError;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use hangar_api::ErrorCode;
use hangar_core::{Config, DataDir, Runtime, Store, StoreApp, StoreError, User};
use notify::event::{ModifyKind, RenameMode};
use notify::{Event, EventKind, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};
use quoll_cache::{Cache, Policy};
use tokio::sync::watch;

use crate::Settings;
use crate::failure::Failure;

/// `hangar.yml`, `.env.global` and the store's apps, each kept until it changes, and the watcher that sees
/// a change no writer of the server says. A clone reads and drops the same values; the watcher stops once the last
/// clone is dropped.
#[derive(Debug, Clone)]
pub(crate) struct StoreFiles {
    store: Arc<Store<Runtime>>,
    values: Values,
    _watch: Arc<Watch>,
}

/// The store's apps, with the `hangar.yml` they were read from: a reader of both takes them from this one value,
/// which a change drops whole, never one of them older than the other.
#[derive(Debug)]
pub(crate) struct Apps {
    /// `hangar.yml`, as the apps were read from it.
    pub(crate) config: Arc<Config>,
    /// The apps, none before the store is cloned.
    pub(crate) all: Vec<StoreApp>,
}

impl Apps {
    /// The apps that are installed.
    pub(crate) fn installed(&self) -> Vec<StoreApp> {
        self.all
            .iter()
            .filter(|app| app.installed)
            .cloned()
            .collect()
    }
}

/// The three values, dropped together, and what tells their followers.
#[derive(Debug, Clone)]
struct Values {
    config: Cache<Arc<Config>>,
    env: Cache<Arc<BTreeMap<String, String>>>,
    apps: Cache<Arc<Apps>>,
    changes: Arc<watch::Sender<()>>,
    /// The paths of each event that dropped the values, in order: what a test awaits, rather than a sleep.
    #[cfg(test)]
    dropped_by: Arc<std::sync::Mutex<Vec<Vec<PathBuf>>>>,
}

impl Values {
    /// Drops the three values, then tells their followers: the next read of each loads it again, a follower's included.
    /// A load that runs keeps nothing.
    fn changed(&self) {
        self.config.invalidate();
        self.env.invalidate();
        self.apps.invalidate();
        self.changes.send_replace(());
    }
}

/// What the load of `.env.global` gives while there is none: a failure, which quoll-cache does not keep, so that the
/// file the first compose command creates is read at the next read; its readers take it as no variable.
#[derive(Debug, thiserror::Error)]
#[error(".env.global is not there yet")]
struct NoEnv;

/// What the load of the apps fails with when `hangar.yml`, which they are read with, cannot be read: told apart from a
/// failure of the apps themselves, as its code is the file's.
#[derive(Debug, thiserror::Error)]
#[error("hangar.yml cannot be read")]
struct ConfigFailed(#[source] StoreError);

/// What a load of a file fails with: the store's error, or the one of a value it waited for.
pub(crate) type LoadFailure = Box<dyn StdError + Send + Sync>;

/// How long a value is kept with no change seen: the net for an event the watcher lost, or a watcher that did not
/// start.
pub(crate) const FRESH_FOR: Duration = Duration::from_secs(600);

/// [`FRESH_FOR`], as quoll-cache's policy.
const FRESH: Policy = Policy::fresh(FRESH_FOR);

impl StoreFiles {
    /// The files of the store of `settings`, read with `runtime`, and watched. Nothing is read before a value is.
    pub(crate) fn of(settings: &Settings, runtime: Runtime) -> Self {
        Self::new(Store::new(
            settings.store_url.clone(),
            settings.data_dir.clone(),
            runtime,
        ))
    }

    /// The files of `store`, watched in its data directory. Nothing is read before a value is.
    pub(crate) fn new(store: Store<Runtime>) -> Self {
        let data_dir = store.data_dir().clone();
        let store = Arc::new(store);
        let values = Self::values(&store);
        let watch = Watch::start(&data_dir, values.clone());

        Self {
            store,
            values,
            _watch: Arc::new(watch),
        }
    }

    /// The files of `store`, not watched, as on a mount that sends no event: a change the server does not make is seen
    /// within 10 minutes alone.
    #[cfg(test)]
    pub(crate) fn unwatched(store: Store<Runtime>) -> Self {
        let store = Arc::new(store);

        Self {
            values: Self::values(&store),
            store,
            _watch: Arc::new(Watch {
                stop: mpsc::channel().0,
                watching: watch::channel(true).1,
            }),
        }
    }

    /// The three values of `store`'s files, none read yet.
    fn values(store: &Arc<Store<Runtime>>) -> Values {
        let config: Cache<Arc<Config>> = Cache::builder().source(store).expire_after(FRESH).build(
            |store: Arc<Store<Runtime>>, _| async move { store.config().await.map(Arc::new) },
        );
        let env: Cache<Arc<BTreeMap<String, String>>> = Cache::builder()
            .source(store)
            .expire_after(FRESH)
            .build(|store: Arc<Store<Runtime>>, _| async move { Self::read_env(&store).await });
        // An app the store shares is no app. The apps read `hangar.yml` from the disk, not from its value, and keep it:
        // the one copy of it for the readers of both, which the value, loaded at another time, may not be.
        let apps: Cache<Arc<Apps>> = Cache::builder().source(store).expire_after(FRESH).build(
            |store: Arc<Store<Runtime>>, _| async move {
                let config = Arc::new(store.config().await.map_err(ConfigFailed)?);
                let all = if store.is_installed().await {
                    store.apps_with(&config).await?
                } else {
                    Vec::new()
                };

                Ok::<_, LoadFailure>(Arc::new(Apps { config, all }))
            },
        );

        Values {
            config,
            env,
            apps,
            changes: Arc::new(watch::Sender::new(())),
            #[cfg(test)]
            dropped_by: Arc::default(),
        }
    }

    /// The users of `hangar.yml`, read apart from the rest of the file, with [`User::list`]: a mistake among them
    /// leaves the other readers working. None when the store has no `hangar.yml` yet.
    async fn read_users(store: &Store<Runtime>) -> Result<Arc<[User]>, LoadFailure> {
        let source = store.config_source().await?;

        if source.is_empty() {
            return Ok(Arc::from([]));
        }

        let users = User::list(&source).map_err(|error| format!("hangar.yml: {error}"))?;

        Ok(Arc::from(users))
    }

    /// The variables of `.env.global`, or [`NoEnv`] while it is not there.
    async fn read_env(
        store: &Store<Runtime>,
    ) -> Result<Arc<BTreeMap<String, String>>, LoadFailure> {
        let env = store.env();

        if !tokio::fs::try_exists(env.file()).await.unwrap_or(true) {
            return Err(NoEnv.into());
        }

        Ok(Arc::new(env.read().await?))
    }

    /// `hangar.yml`, parsed.
    ///
    /// # Errors
    ///
    /// When it cannot be read, or does not parse: the store's error, in [`code`](Self::code).
    pub(crate) async fn config(&self) -> Result<Arc<Config>, quoll_cache::Error> {
        self.values.config.get().await
    }

    /// `hangar.yml` as it is on the disk now, read again rather than kept: for a decision that acts on it, as a backup
    /// or a compose batch, which a change not seen yet must not mislead, on a mount that sends no event.
    ///
    /// # Errors
    ///
    /// When it cannot be read, or does not parse.
    pub(crate) async fn config_on_disk(&self) -> Result<Config, StoreError> {
        self.store.config().await
    }

    /// `hangar.yml` as it is on the disk now, `None` while there is none, which is not a file that declares nothing: in
    /// the middle of a pull, which removes it before it writes it back, what acts on it does nothing.
    ///
    /// # Errors
    ///
    /// When it cannot be read, or does not parse.
    pub(crate) async fn written_config(&self) -> Result<Option<Config>, StoreError> {
        self.store.written_config().await
    }

    /// Whether the store's repository has been cloned: before, there is no `hangar.yml` to read.
    pub(crate) async fn is_installed(&self) -> bool {
        self.store.is_installed().await
    }

    /// The store's apps as they are on the disk now, with the `hangar.yml` read again they are read with: for a
    /// decision that acts on them, as the update of the apps.
    ///
    /// # Errors
    ///
    /// The code of a `hangar.yml`, `store/` or `app-installed/` that cannot be read.
    pub(crate) async fn apps_on_disk(&self) -> Result<Apps, ErrorCode> {
        let config = self
            .store
            .config()
            .await
            .map_err(|error| Failure::store_code(ErrorCode::ConfigUnreadable, &error))?;
        let all = if self.store.is_installed().await {
            self.store
                .apps_with(&config)
                .await
                .map_err(|error| Failure::store_code(ErrorCode::AppsUnreadable, &error))?
        } else {
            Vec::new()
        };

        Ok(Apps {
            config: Arc::new(config),
            all,
        })
    }

    /// The users `hangar.yml` lists, with no hash of the environment filled in, read from the disk at each call, not
    /// kept: they guard every access, and a user removed by hand is refused at once, whether or not the watcher saw it.
    ///
    /// # Errors
    ///
    /// When the file cannot be read, or its users are wrong.
    pub(crate) async fn users_on_disk(&self) -> Result<Arc<[User]>, LoadFailure> {
        Self::read_users(&self.store).await
    }

    /// The variables of `.env.global` as it is on the disk now, none while it is not there, not kept: what masks the
    /// output the page sees, so that a secret added by hand is masked whether or not the watcher saw it.
    ///
    /// # Errors
    ///
    /// When it is there but cannot be read.
    pub(crate) async fn env_on_disk(&self) -> Result<Arc<BTreeMap<String, String>>, LoadFailure> {
        match Self::read_env(&self.store).await {
            Err(error) if error.downcast_ref::<NoEnv>().is_some() => Ok(Arc::default()),
            read => read,
        }
    }

    /// The variables of `.env.global`, none while it is not there.
    ///
    /// # Errors
    ///
    /// When it is there but cannot be read.
    pub(crate) async fn env(&self) -> Result<Arc<BTreeMap<String, String>>, quoll_cache::Error> {
        match self.values.env.get().await {
            Err(error) if error.downcast_ref::<NoEnv>().is_some() => Ok(Arc::default()),
            read => read,
        }
    }

    /// The store's apps, none before it is cloned, with the `hangar.yml` they were read from.
    ///
    /// # Errors
    ///
    /// When `hangar.yml`, `store/` or `app-installed/` cannot be read.
    pub(crate) async fn apps(&self) -> Result<Arc<Apps>, quoll_cache::Error> {
        self.values.apps.get().await
    }

    /// The store's apps that are installed.
    ///
    /// # Errors
    ///
    /// As [`apps`](Self::apps).
    pub(crate) async fn installed_apps(&self) -> Result<Vec<StoreApp>, quoll_cache::Error> {
        Ok(self.apps().await?.installed())
    }

    /// Once the watcher's first watches are in place, or it gave up.
    #[cfg(test)]
    pub(crate) async fn watching(&self) {
        let mut watching = self._watch.watching.clone();

        // A watcher that gave up drops its sender: nothing more to wait for.
        let _ = watching.wait_for(|ready| *ready).await;
    }

    /// Once the watcher has dropped the values for an event of `marker`, a folder it creates: as the watcher takes the
    /// events in order, every one before it has been taken. Whether it is the first event that dropped them.
    #[cfg(test)]
    pub(crate) async fn is_first_drop(&self, marker: &Path) -> bool {
        std::fs::create_dir(marker).expect("the marker created");

        let dropped = || {
            self.values
                .dropped_by
                .lock()
                .expect("no test panics with the lock")
                .clone()
        };

        tests::seen("the marker's event", || async {
            dropped()
                .iter()
                .any(|paths| paths.iter().any(|path| path == marker))
        })
        .await;

        dropped()
            .first()
            .is_some_and(|paths| paths.iter().any(|path| path == marker))
    }

    /// Says that a file of the store changed, `hangar.yml`, `.env.global` or an app's, or an app was linked or
    /// unlinked: the three values are read again, and the followers of [`changes`](Self::changes) told. The watcher
    /// says so of every writer it sees; the server of each write it makes, so that the next read sees it without
    /// waiting for the watcher.
    pub(crate) fn changed(&self) {
        self.values.changed();
    }

    /// What tells each time the store's files may have changed, from now on, once their values are dropped: a
    /// follower reads them again, as the crons of the backups read `hangar.yml`.
    pub(crate) fn changes(&self) -> watch::Receiver<()> {
        self.values.changes.subscribe()
    }

    /// The store's error that `error` carries, the apps' read of `hangar.yml` included.
    pub(crate) fn store_error(error: &quoll_cache::Error) -> Option<&StoreError> {
        error
            .downcast_ref::<StoreError>()
            .or_else(|| {
                error
                    .downcast_ref::<ConfigFailed>()
                    .map(|ConfigFailed(error)| error)
            })
            .or_else(|| {
                error
                    .downcast_ref::<quoll_cache::Error>()
                    .and_then(Self::store_error)
            })
    }

    /// The code of `error`, a read of a file of the store that failed: for an invalid `hangar.yml`, its field at fault;
    /// else `failed`, once `error` is logged whole, or `config.unreadable` for a read of the apps that failed on
    /// `hangar.yml`.
    pub(crate) fn code(failed: ErrorCode, error: &quoll_cache::Error) -> ErrorCode {
        let failed = if error.downcast_ref::<ConfigFailed>().is_some() {
            ErrorCode::ConfigUnreadable
        } else {
            failed
        };

        match Self::store_error(error) {
            Some(error) => Failure::store_code(failed, error),
            None => Failure::logged_code(failed, error),
        }
    }

    /// The answer of `error`, as [`code`](Self::code) words it.
    pub(crate) fn failure(failed: ErrorCode, error: &quoll_cache::Error) -> quoll::Error {
        Self::code(failed, error).into()
    }
}

/// What the watcher's thread is told: an event of notify, or to stop.
enum Watched {
    /// What notify saw, or its error.
    Event(notify::Result<Event>),
    /// The last [`StoreFiles`] is dropped.
    Stop,
}

/// The watcher of the store's files: a thread of its own, which owns notify's watcher, and stops once this is dropped.
#[derive(Debug)]
struct Watch {
    stop: mpsc::Sender<Watched>,
    /// Whether the first watches are in place, or the watcher gave up: what a test awaits, rather than a sleep.
    #[cfg(test)]
    watching: watch::Receiver<bool>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        // A thread that ended already is told nothing.
        let _ = self.stop.send(Watched::Stop);
    }
}

/// The folders watched: the data directory itself, which holds `.env.global` and sees `app-store/` and
/// `app-installed/` come and go, `app-store/` whole, and the links of `app-installed/`.
#[derive(Debug)]
struct Folders {
    root: PathBuf,
    store: PathBuf,
    installed: PathBuf,
}

impl Folders {
    /// How `path` is watched, when it is `app-store/` or `app-installed/`.
    fn mode(&self, path: &Path) -> Option<RecursiveMode> {
        if path == self.store {
            Some(RecursiveMode::Recursive)
        } else if path == self.installed {
            Some(RecursiveMode::NonRecursive)
        } else {
            None
        }
    }

    /// Whether every path of `event` is inside a `.git` folder of `app-store/`: git's own files, thousands on a pull,
    /// which no reader reads. What the pull writes outside it is seen, and so is the folder itself, created or
    /// removed, which says whether the store is cloned. An event of no path, a rescan, is not passed over.
    fn is_in_git(&self, event: &Event) -> bool {
        !event.paths.is_empty()
            && event.paths.iter().all(|path| {
                path.strip_prefix(&self.store)
                    .ok()
                    .and_then(Path::parent)
                    .is_some_and(|parent| {
                        parent.components().any(|part| part.as_os_str() == ".git")
                    })
            })
    }
}

impl Watch {
    /// Watches the store's files of `data_dir`, each event dropping `values`. A watcher that does not start is logged
    /// once, at `WARN`: the values are then fresh for 10 minutes alone.
    fn start(data_dir: &DataDir, values: Values) -> Self {
        let (sender, events) = mpsc::channel();
        let folders = Folders {
            root: data_dir.root().to_owned(),
            store: data_dir.store().to_owned(),
            installed: data_dir.installed().to_owned(),
        };
        let notified = sender.clone();
        let (ready, watching) = watch::channel(false);
        let started = std::thread::Builder::new()
            .name("store-files".to_owned())
            .spawn(move || Self::run(&folders, &values, notified, &events, &ready));

        if let Err(error) = started {
            Self::not_watched(&error);
        }

        #[cfg(not(test))]
        drop(watching);

        Self {
            stop: sender,
            #[cfg(test)]
            watching,
        }
    }

    /// The watcher's thread: drops `values` at each event, an error or a rescan included, until told to stop; and
    /// watches `app-store/` or `app-installed/` again once it appears, created or renamed into place.
    fn run(
        folders: &Folders,
        values: &Values,
        notified: mpsc::Sender<Watched>,
        events: &mpsc::Receiver<Watched>,
        ready: &watch::Sender<bool>,
    ) {
        // The core kinds alone: with the access events, each read of a file would drop the values.
        let config = notify::Config::default().with_event_kinds(EventKindMask::CORE);
        let watcher = RecommendedWatcher::new(
            move |event| {
                // A thread that stopped is told nothing.
                let _ = notified.send(Watched::Event(event));
            },
            config,
        );
        let mut watcher = match watcher {
            Ok(watcher) => watcher,
            Err(error) => return Self::not_watched(&error),
        };

        // A data directory not there is not made, which is the operator's to mount: the watcher gives up, logged once,
        // and each value is read again once it is no longer fresh.
        if let Err(error) = watcher.watch(&folders.root, RecursiveMode::NonRecursive) {
            return Self::not_watched(&error);
        }

        // What was written before the watch was in place, as `.env.global`, is read again.
        values.changed();

        // Not there yet, each is watched once it appears, which the watch of the data directory sees.
        for folder in [&folders.store, &folders.installed] {
            Self::appeared(&mut watcher, folders, values, folder);
        }

        ready.send_replace(true);

        while let Ok(Watched::Event(event)) = events.recv() {
            if let Ok(event) = &event
                && folders.is_in_git(event)
            {
                continue;
            }

            #[cfg(test)]
            values
                .dropped_by
                .lock()
                .expect("no test panics with the lock")
                .push(
                    event
                        .as_ref()
                        .map(|event| event.paths.clone())
                        .unwrap_or_default(),
                );
            values.changed();

            let Ok(event) = event else { continue };

            if Self::puts_in_place(event.kind) {
                for path in &event.paths {
                    Self::appeared(&mut watcher, folders, values, path);
                }
            }
        }
    }

    /// Whether an event of `kind` may put a folder in place: created, or renamed to it, as by `mv app-store.bak
    /// app-store`; a rename of no side, as macOS and the BSDs report one, may be.
    fn puts_in_place(kind: EventKind) -> bool {
        matches!(
            kind,
            EventKind::Create(_)
                | EventKind::Modify(ModifyKind::Name(
                    RenameMode::To | RenameMode::Both | RenameMode::Any
                ))
        )
    }

    /// Watches `path` when it is `app-store/` or `app-installed/`, then drops `values`: what was written in it before
    /// its watch was in place, as by a clone, is read again. A folder not there is watched once it appears; a watch
    /// that fails otherwise, as past inotify's `max_user_watches`, is logged.
    fn appeared(watcher: &mut RecommendedWatcher, folders: &Folders, values: &Values, path: &Path) {
        let Some(mode) = folders.mode(path) else {
            return;
        };

        match watcher.watch(path, mode) {
            Ok(()) => values.changed(),
            Err(error) if Self::is_missing(&error) => {}
            Err(error) => tracing::warn!(
                folder = %path.display(),
                error = %Failure::chain(&error),
                "a folder of the store is not watched: a change in it is read within 10 minutes"
            ),
        }
    }

    /// Whether `error` says the path to watch is not there.
    fn is_missing(error: &notify::Error) -> bool {
        match &error.kind {
            notify::ErrorKind::PathNotFound => true,
            notify::ErrorKind::Io(error) => error.kind() == std::io::ErrorKind::NotFound,
            _ => false,
        }
    }

    /// Logs that the store's files are not watched.
    fn not_watched(error: &(dyn StdError + 'static)) {
        tracing::warn!(
            error = %Failure::chain(error),
            "the store's files are not watched: a change the server does not make is read within 10 minutes"
        );
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use hangar_core::{DataDir, Runtime, Store};

    use super::{FRESH_FOR, StoreFiles};

    /// How long a change written outside the server takes to be seen, at most.
    const SEEN_WITHIN: Duration = Duration::from_secs(5);

    /// Waits until `check` holds, asked every 20 ms; panics, naming `what`, past [`SEEN_WITHIN`].
    pub(crate) async fn seen<F, Fut>(what: &str, mut check: F)
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = bool>,
    {
        let deadline = tokio::time::Instant::now() + SEEN_WITHIN;

        while !check().await {
            assert!(
                tokio::time::Instant::now() < deadline,
                "{what} is not seen within {SEEN_WITHIN:?}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// The store's files of the data directory at `dir`, watched.
    fn files(dir: &tempfile::TempDir) -> StoreFiles {
        let data_dir = DataDir::new(dir.path()).expect("a data directory");

        StoreFiles::new(Store::new(String::new(), data_dir, Runtime::new()))
    }

    #[tokio::test]
    async fn loads_each_value_once_for_a_loop_of_reads_that_writes_nothing() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let config = dir.path().join("app-store/config");

        std::fs::create_dir_all(dir.path().join("app-store/.git")).expect("created");
        std::fs::create_dir_all(dir.path().join("app-installed")).expect("created");
        std::fs::create_dir_all(&config).expect("created");
        std::fs::write(config.join("hangar.yml"), "categories: []\n").expect("written");
        std::fs::write(dir.path().join(".env.global"), "TOKEN=1\n").expect("written");

        let files = files(&dir);

        files.watching().await;

        let first = (
            files.config().await.expect("read"),
            files.env().await.expect("read"),
            files.apps().await.expect("read"),
        );

        for _ in 0..100 {
            assert!(Arc::ptr_eq(&first.0, &files.config().await.expect("read")));
            assert!(Arc::ptr_eq(&first.1, &files.env().await.expect("read")));
            assert!(Arc::ptr_eq(&first.2, &files.apps().await.expect("read")));
        }

        // A read is no event: the marker made after them is the first that drops the values.
        assert!(files.is_first_drop(&dir.path().join("marker")).await);
    }

    #[tokio::test]
    async fn drops_nothing_for_what_git_writes_in_its_own_folder() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let git = dir.path().join("app-store/.git");

        std::fs::create_dir_all(git.join("objects")).expect("created");
        write_config(&dir.path().join("app-store"), "Before");

        let files = files(&dir);

        files.watching().await;

        // As a pull writes git's objects, its index and its refs.
        for n in 0..50 {
            std::fs::write(git.join(format!("objects/{n}")), "object").expect("written");
        }
        std::fs::write(git.join("index"), "index").expect("written");

        // None of them drops the values, nor so wakes the crons: the marker made after them is the first.
        assert!(files.is_first_drop(&dir.path().join("marker")).await);

        // What the pull writes outside `.git` is seen.
        write_config(&dir.path().join("app-store"), "After");

        seen("hangar.yml written by the pull", || async {
            categories(&files).await == ["After"]
        })
        .await;
    }

    /// The categories of the `hangar.yml` of `files`, by name; none while it cannot be read.
    async fn categories(files: &StoreFiles) -> Vec<String> {
        files.config().await.map_or_else(
            |_| Vec::new(),
            |config| {
                config
                    .categories
                    .iter()
                    .map(|category| category.name.clone())
                    .collect()
            },
        )
    }

    /// Writes a `hangar.yml` of one category, `name`, in the store at `store`.
    fn write_config(store: &std::path::Path, name: &str) {
        std::fs::create_dir_all(store.join("config")).expect("created");
        std::fs::write(
            store.join("config/hangar.yml"),
            format!("categories:\n  - {{ name: {name}, color: blue, stacks: [] }}\n"),
        )
        .expect("written");
    }

    #[tokio::test]
    async fn watches_a_store_moved_into_place() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let aside = dir.path().join("app-store.bak");

        write_config(&aside, "Moved");

        let files = files(&dir);

        assert!(categories(&files).await.is_empty(), "no store yet");

        std::fs::rename(&aside, dir.path().join("app-store")).expect("moved");

        seen("the store moved into place", || async {
            categories(&files).await == ["Moved"]
        })
        .await;

        // Watched in its turn: an edit inside it is seen.
        write_config(&dir.path().join("app-store"), "Edited");

        seen("an edit of the store moved into place", || async {
            categories(&files).await == ["Edited"]
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn makes_no_data_directory_and_reads_one_made_after_the_start_once_its_values_are_not_fresh()
     {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let root = dir.path().join("data");
        let files = StoreFiles::new(Store::new(
            String::new(),
            DataDir::new(&root).expect("a data directory"),
            Runtime::new(),
        ));

        // Kept: no `hangar.yml` places no category.
        assert!(categories(&files).await.is_empty());

        // The watcher gave up on it, and made none: it is the operator's to mount.
        files.watching().await;

        assert!(!root.exists(), "no data directory made");

        write_config(&root.join("app-store"), "Late");

        assert!(
            categories(&files).await.is_empty(),
            "still fresh, the value is kept"
        );

        tokio::time::advance(FRESH_FOR + Duration::from_secs(1)).await;

        assert_eq!(
            categories(&files).await,
            ["Late"],
            "read again once no longer fresh"
        );
    }

    #[tokio::test]
    async fn says_hangar_yml_is_unreadable_when_the_apps_fail_on_it() {
        let dir = tempfile::tempdir().expect("a temporary directory");

        std::fs::create_dir_all(dir.path().join("app-store/.git")).expect("created");
        // A folder in the file's place: it cannot be read.
        std::fs::create_dir_all(dir.path().join("app-store/config/hangar.yml")).expect("created");

        let files = files(&dir);
        let error = files.apps().await.expect_err("hangar.yml cannot be read");

        assert_eq!(
            StoreFiles::code(hangar_api::ErrorCode::AppsUnreadable, &error),
            hangar_api::ErrorCode::ConfigUnreadable
        );
    }

    #[tokio::test]
    async fn sees_env_global_written_outside_the_server() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let files = files(&dir);
        let env = dir.path().join(".env.global");

        assert!(files.env().await.expect("read").is_empty(), "no file yet");

        std::fs::write(&env, "TOKEN=1\n").expect("written");

        seen("a .env.global created", || async {
            files
                .env()
                .await
                .expect("read")
                .get("TOKEN")
                .map(String::as_str)
                == Some("1")
        })
        .await;

        std::fs::write(&env, "TOKEN=2\n").expect("written");

        seen("a .env.global changed", || async {
            files
                .env()
                .await
                .expect("read")
                .get("TOKEN")
                .map(String::as_str)
                == Some("2")
        })
        .await;
    }
}
