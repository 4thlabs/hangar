//! The store's files as the server reads them: `hangar.yml` parsed, its users, the variables of `.env.global`, and
//! the store's apps. Each is one value of quoll-cache, read at the start on the Tokio runtime, watched or not, then
//! kept until a change reloads it: never after a time. A read loads only a value with none kept, and never replaces a
//! kept one. So a request or a call reads no file, but while no value of it is kept: a `hangar.yml` broken at the
//! start is read at each read of its users until it parses, and a `.env.global` not there in a cloned store at each
//! read of its variables until a deploy writes it, unless the server started before the clone, which keeps the empty
//! value it read then.
//!
//! One rule holds for every reader: a file of the store is read whole or not at all. A load that finds a file not
//! there or empty, as git and editors leave it while they write it, fails with [`BeingWritten`], and one that finds it
//! not parsing fails with its own error; either way quoll-cache keeps the last whole value, which every reader gets.
//! Before any whole value, a reader gets none: no file of a store not cloned yet declares anything. The apps are no
//! file: they are listed from `store/` and `app-installed/` with the `hangar.yml` its value keeps, which the same
//! reload has just read, so a change of the apps is a value of its own, never a failure that carries one. Every reader
//! takes the value kept, `config()`, `users()`, `env()` or `apps()`, a decision that acts as one that shows.
//!
//! A change is seen at four events, each one reload of the four values in order: `hangar.yml`, its users and
//! `.env.global`, then the apps. No other code replaces a value. A watcher of the data directory sees the writers
//! outside the server, the CLI, git, an editor over SSH, within moments: the data directory itself and
//! `app-installed/`, not recursive, and `app-store/` recursive, never `app-data/` nor `app-backups/`; it gathers its
//! events, an error or an overflow included, until 100 ms after the first, then reloads. The server says so of each
//! write it makes, [`StoreFiles::changed`], which awaits the reload, so that it reads its own writes at once; a sync of
//! the store says so too, even with nothing to pull. A restart reads them anew. A change the watcher misses, as a write
//! through another mount of the data directory than the server's, is read at the next of these. A change reloads,
//! never drops: a reader is never left waiting for a load, nor with none.

use std::collections::BTreeMap;
use std::error::Error as StdError;
use std::future::IntoFuture;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use hangar_api::ErrorCode;
use hangar_core::{Config, DataDir, Dotenv, Runtime, Store, StoreApp, StoreError, User};
use notify::event::{ModifyKind, RenameMode};
use notify::{Event, EventKind, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};
use quoll_cache::{Cache, Changes, Policy};
use tokio::sync::watch;

use crate::Settings;
use crate::failure::Failure;

/// `hangar.yml`, its users, `.env.global` and the store's apps, each the last whole value read, and the watcher that
/// sees a change no writer of the server says. A clone reads and reloads the same values; the watcher stops once the
/// last clone is dropped.
#[derive(Debug, Clone)]
pub(crate) struct StoreFiles {
    values: Values,
    _watch: Arc<Watch>,
}

/// The store's apps, with the `hangar.yml` they were read from: a reader of both takes them from this one value,
/// never one of them older than the other.
#[derive(Debug, Default, PartialEq)]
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

/// The four values, reloaded together.
#[derive(Debug, Clone)]
struct Values {
    config: Cache<Arc<Config>>,
    users: Cache<Arc<[User]>>,
    env: Cache<Arc<BTreeMap<String, String>>>,
    apps: Cache<Arc<Apps>>,
    /// The paths of each event that reloaded the values, in order: what a test awaits, rather than a sleep.
    #[cfg(test)]
    reloaded_by: Arc<std::sync::Mutex<Vec<Vec<PathBuf>>>>,
}

impl Values {
    /// Reloads the four values now, the one load of an event, and waits for the loads: `hangar.yml`, its users and
    /// `.env.global` together, then the apps, which take the `hangar.yml` this reload has just kept. A load that fails
    /// leaves its last whole value, and is logged, as [`failed`](Self::failed) says. No other code reloads a value: a
    /// read loads only a value with none kept.
    async fn reload(&self) {
        let (config, users, env) = tokio::join!(
            self.config.refresh().into_future(),
            self.users.refresh().into_future(),
            self.env.refresh().into_future(),
        );
        let apps = self.apps.refresh().await;

        // Awaited, a load that fails is logged by no one else: quoll-cache logs only a failure no reader waits for.
        if let Err(error) = config {
            Self::failed("hangar.yml", &error);
        }
        if let Err(error) = users {
            Self::failed("the users of hangar.yml", &error);
        }
        if let Err(error) = env {
            Self::failed(".env.global", &error);
        }
        if let Err(error) = apps {
            Self::failed("the store's apps", &error);
        }
    }

    /// Logs at `WARN` that the reload of `value` failed with `error`, from that error alone, in one text true whether
    /// or not a whole value is kept: its readers keep its last whole value, or, while none was read whole, each read
    /// tries the file again. Not logged: the apps failing on `hangar.yml`, which its own failure says. Given no value,
    /// it can start, join or serve no load: the reload is the one load of its event.
    fn failed(value: &str, error: &quoll_cache::Error) {
        if error.downcast_ref::<ConfigFailed>().is_some() {
            return;
        }

        tracing::warn!(
            value,
            error = %Failure::chain(error),
            "a file of the store did not read whole: its readers keep its last whole value, or, while none was read \
             whole, each read tries the file again"
        );
    }
}

/// What the load of a file of the store fails with while the file is not there or empty, once the store is cloned:
/// as git and editors leave it while they write it, which is no file that declares nothing. Its last whole value
/// stands. No reader sees it: [`StoreFiles`] gives the last whole value, or none.
#[derive(Debug, thiserror::Error)]
#[error("{} is not there or empty, as while it is written", path.display())]
struct BeingWritten {
    path: PathBuf,
}

/// What the load of the apps fails with when `hangar.yml`, which they are read with, cannot be read: told apart from a
/// failure of the apps themselves, as its code is the file's.
#[derive(Debug, thiserror::Error)]
#[error("hangar.yml cannot be read")]
struct ConfigFailed(#[source] quoll_cache::Error);

/// What a load of a file fails with: the store's error, [`BeingWritten`], or the one of a value it waited for.
pub(crate) type LoadFailure = Box<dyn StdError + Send + Sync>;

/// Each value's policy: kept until an event's reload replaces it, and never loaded again on a timer, a failed load
/// included, which quoll-cache would otherwise try again every 2 s to 10 minutes while the value is followed, as by the
/// crons of the backups. A read with no value kept still loads, so that a `hangar.yml` broken at the start is read
/// again at each read of its users until it parses, and a `.env.global` not there in a cloned store, while no value of
/// it is kept, at each read of its variables until a deploy writes it. quoll-cache takes a wait of 100 years or more
/// as never.
const KEPT: Policy = Policy::fresh(Duration::MAX).retry(Duration::MAX);

/// How long the watcher's events are gathered into one reload: git writes hundreds of files in a pull.
const BURST: Duration = Duration::from_millis(100);

impl StoreFiles {
    /// The files of the store of `settings`, read with `runtime` and watched, as [`new`](Self::new) says.
    pub(crate) fn of(settings: &Settings, runtime: Runtime) -> Self {
        Self::new(Store::new(
            settings.store_url.clone(),
            settings.data_dir.clone(),
            runtime,
        ))
    }

    /// The files of `store`, read at once and watched in its data directory, the reloads on the Tokio runtime this runs
    /// on; outside one, each value is read at its first read.
    pub(crate) fn new(store: Store<Runtime>) -> Self {
        let data_dir = store.data_dir().clone();
        let values = Self::values(&Arc::new(store));
        let watch = Watch::start(&data_dir, values.clone());

        Self {
            values,
            _watch: Arc::new(watch),
        }
    }

    /// The files of `store`, not watched, as on a mount that sends no event: a change the server does not make is seen
    /// at the next [`changed`](Self::changed) alone, and a value is read at its first read.
    #[cfg(test)]
    pub(crate) fn unwatched(store: Store<Runtime>) -> Self {
        Self {
            values: Self::values(&Arc::new(store)),
            _watch: Arc::new(Watch {
                stop: mpsc::channel().0,
                watching: watch::channel(true).1,
            }),
        }
    }

    /// The four values of `store`'s files, none read yet.
    fn values(store: &Arc<Store<Runtime>>) -> Values {
        let config: Cache<Arc<Config>> = Cache::builder().source(store).expire_after(KEPT).build(
            |store: Arc<Store<Runtime>>, _| async move {
                Ok::<_, LoadFailure>(Arc::new(Self::read_config(&store).await?))
            },
        );
        let users: Cache<Arc<[User]>> = Cache::builder()
            .source(store)
            .expire_after(KEPT)
            .build(|store: Arc<Store<Runtime>>, _| async move { Self::read_users(&store).await });
        let env: Cache<Arc<BTreeMap<String, String>>> = Cache::builder()
            .source(store)
            .expire_after(KEPT)
            .build(|store: Arc<Store<Runtime>>, _| async move { Self::read_env(&store).await });
        let apps: Cache<Arc<Apps>> = Cache::builder()
            .source(&(Arc::clone(store), config.clone()))
            .expire_after(KEPT)
            .build(
                |(store, config): (Arc<Store<Runtime>>, Cache<Arc<Config>>), _| async move {
                    Self::read_apps(&store, &config).await
                },
            );

        Values {
            config,
            users,
            env,
            apps,
            #[cfg(test)]
            reloaded_by: Arc::default(),
        }
    }

    /// The text of `file`, a file of the store, read whole: `None` while it is not there and the store is not cloned,
    /// which then declares nothing.
    ///
    /// # Errors
    ///
    /// [`BeingWritten`] while it is not there, once the store is cloned, or empty; the store's error when it cannot be
    /// read.
    async fn read_whole(
        store: &Store<Runtime>,
        file: &Path,
    ) -> Result<Option<String>, LoadFailure> {
        let bytes = match tokio::fs::read(file).await {
            Ok(bytes) => bytes,
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound && !store.is_installed().await =>
            {
                return Ok(None);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => {
                return Err(StoreError::Io {
                    action: "read",
                    path: file.to_owned(),
                    source: error,
                }
                .into());
            }
        };

        if bytes.is_empty() {
            return Err(BeingWritten {
                path: file.to_owned(),
            }
            .into());
        }

        // Decoded as the core decodes it, a byte that is not UTF-8 replaced rather than failing the file.
        Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
    }

    /// The store's apps, with the `hangar.yml` they are read from: the one `config` keeps, which an event's reload
    /// replaces before it reloads the apps, so that the apps rest on the `hangar.yml` of the same event; its last whole
    /// one while the file is not whole, or the defaults while none was read whole and the file is not there or empty.
    /// The apps are a value either way, current with `store/` and `app-installed/`. An app the store shares is no
    /// app. `store/` is listed whenever it is there, and an app whose `compose.yml` does not read is skipped and
    /// logged, the others current: the rule of the whole file is `hangar.yml`'s, not an app's.
    ///
    /// # Errors
    ///
    /// [`ConfigFailed`] when `hangar.yml` is not whole and `config` serves none, as one that does not parse before any
    /// whole one; the store's error when `store/` or `app-installed/` cannot be read.
    async fn read_apps(
        store: &Store<Runtime>,
        config: &Cache<Arc<Config>>,
    ) -> Result<Arc<Apps>, LoadFailure> {
        let config = Self::config_of(config).await.map_err(ConfigFailed)?;
        let all = store.apps_with(&config).await?;

        Ok(Arc::new(Apps { config, all }))
    }

    /// `hangar.yml`, read whole and parsed; the defaults before the store is cloned.
    async fn read_config(store: &Store<Runtime>) -> Result<Config, LoadFailure> {
        let file = store.data_dir().config_file();
        let Some(source) = Self::read_whole(store, file).await? else {
            return Ok(Config::default());
        };

        Ok(Config::parse(&source).map_err(|source| StoreError::Config {
            path: file.to_owned(),
            source,
        })?)
    }

    /// The users of `hangar.yml`, read whole, apart from the rest of the file, with [`User::list`]: a mistake among
    /// them leaves the other readers working. None before the store is cloned.
    async fn read_users(store: &Store<Runtime>) -> Result<Arc<[User]>, LoadFailure> {
        let file = store.data_dir().config_file();
        let Some(source) = Self::read_whole(store, file).await? else {
            return Ok(Arc::from([]));
        };
        let users = User::list(&source).map_err(|source| StoreError::Config {
            path: file.to_owned(),
            source,
        })?;

        Ok(Arc::from(users))
    }

    /// The variables of `.env.global`, read whole; none while it is not there before the store is cloned.
    async fn read_env(
        store: &Store<Runtime>,
    ) -> Result<Arc<BTreeMap<String, String>>, LoadFailure> {
        let Some(source) = Self::read_whole(store, store.env().file()).await? else {
            return Ok(Arc::default());
        };

        Ok(Arc::new(Dotenv::parse(&source)))
    }

    /// `read`, or none when it failed on a file being written with no whole value kept yet.
    fn or_none<V: Default>(read: Result<V, quoll_cache::Error>) -> Result<V, quoll_cache::Error> {
        match read {
            Err(error) if error.downcast_ref::<BeingWritten>().is_some() => Ok(V::default()),
            read => read,
        }
    }

    /// `hangar.yml`, the last whole one read.
    ///
    /// # Errors
    ///
    /// When it cannot be read, or does not parse, and none was read whole: the store's error, in [`code`](Self::code).
    pub(crate) async fn config(&self) -> Result<Arc<Config>, quoll_cache::Error> {
        Self::or_none(self.values.config.get().await)
    }

    /// `hangar.yml` as `config` keeps it, for the load of the apps: never read again here, but loaded while `config`
    /// has none kept, or the defaults while none was read whole and the file is not there or empty.
    async fn config_of(config: &Cache<Arc<Config>>) -> Result<Arc<Config>, quoll_cache::Error> {
        Self::or_none(config.get().await)
    }

    /// What follows `hangar.yml`, as the crons of the backups do: the last whole one, then each whole one that differs,
    /// and a failure while none was read whole. A failure after a whole one is no change: it stands. The state comes
    /// first, a file never read loaded for it.
    pub(crate) fn config_changes(&self) -> Changes<Arc<Config>> {
        self.values.config.changes()
    }

    /// The users `hangar.yml` lists, with no hash of the environment filled in, the last whole list read. None before
    /// the store is cloned. While no list was read whole, each read loads the file again, until its users parse.
    ///
    /// # Errors
    ///
    /// When the file cannot be read, or its users are wrong, and no list was read whole.
    pub(crate) async fn users(&self) -> Result<Arc<[User]>, quoll_cache::Error> {
        Self::or_none(self.values.users.get().await)
    }

    /// The variables of `.env.global`, the last whole file read; none while it is not there before the store is cloned.
    ///
    /// # Errors
    ///
    /// When it cannot be read, and none was read whole.
    pub(crate) async fn env(&self) -> Result<Arc<BTreeMap<String, String>>, quoll_cache::Error> {
        Self::or_none(self.values.env.get().await)
    }

    /// The store's apps, none before it is cloned, with the `hangar.yml` they were read from, its last whole one while
    /// it is not whole, or the defaults before any. An app whose `compose.yml` does not read is skipped.
    ///
    /// # Errors
    ///
    /// When `store/` or `app-installed/` cannot be read, or `hangar.yml` does not parse, and the apps were never read.
    pub(crate) async fn apps(&self) -> Result<Arc<Apps>, quoll_cache::Error> {
        self.values.apps.get().await
    }

    /// What follows the store's apps, as the stats feed does: each read that differs from the one before it. The state
    /// comes first, the apps never read loaded for it.
    pub(crate) fn apps_changes(&self) -> Changes<Arc<Apps>> {
        self.values.apps.changes()
    }

    /// The store's apps that are installed.
    ///
    /// # Errors
    ///
    /// As [`apps`](Self::apps).
    #[cfg(test)]
    pub(crate) async fn installed_apps(&self) -> Result<Vec<StoreApp>, quoll_cache::Error> {
        Ok(self.apps().await?.installed())
    }

    /// Once the restart's reload is over, after the watcher's first watches are in place, or it gave up.
    #[cfg(test)]
    pub(crate) async fn watching(&self) {
        let mut watching = self._watch.watching.clone();

        // A thread that did not start drops its sender: nothing more to wait for.
        let _ = watching.wait_for(|ready| *ready).await;
    }

    /// Once the watcher has reloaded the values for an event of `marker`, a folder it creates: as the watcher takes the
    /// events in order, every one before it has been taken. Whether it is the first event that reloaded them.
    #[cfg(test)]
    pub(crate) async fn is_first_reload(&self, marker: &Path) -> bool {
        std::fs::create_dir(marker).expect("the marker created");

        let reloaded = || {
            self.values
                .reloaded_by
                .lock()
                .expect("no test panics with the lock")
                .clone()
        };

        tests::seen("the marker's event", || async {
            reloaded()
                .iter()
                .any(|paths| paths.iter().any(|path| path == marker))
        })
        .await;

        reloaded()
            .first()
            .is_some_and(|paths| paths.iter().any(|path| path == marker))
    }

    /// Says that the server wrote a file of the store, `hangar.yml`, `.env.global` or an app's, or linked or unlinked
    /// an app, and waits for the four values reloaded: the next read sees the write, without waiting for the watcher.
    pub(crate) async fn changed(&self) {
        self.values.reload().await;
    }

    /// The store's error that `error` carries, the apps' read of `hangar.yml` included.
    pub(crate) fn store_error(error: &quoll_cache::Error) -> Option<&StoreError> {
        error
            .downcast_ref::<StoreError>()
            .or_else(|| {
                error
                    .downcast_ref::<ConfigFailed>()
                    .and_then(|ConfigFailed(error)| Self::store_error(error))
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
    /// Whether the restart's reload is over: what a test awaits, rather than a sleep.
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
/// `app-installed/` come and go; `app-store/` itself, which sees its folders come and go, and each of them whole but
/// `.git`, whose objects and refs would take thousands of inotify's watches for files no reader reads; and the links of
/// `app-installed/`.
#[derive(Debug)]
struct Folders {
    root: PathBuf,
    store: PathBuf,
    installed: PathBuf,
}

impl Folders {
    /// How `path` is watched, when it is `app-store/`, a folder of it but `.git`, or `app-installed/`.
    fn mode(&self, path: &Path) -> Option<RecursiveMode> {
        if path == self.store || path == self.installed {
            Some(RecursiveMode::NonRecursive)
        } else if self.is_store_folder(path) {
            Some(RecursiveMode::Recursive)
        } else {
            None
        }
    }

    /// Whether `path` is a folder of `app-store/` itself, other than `.git`.
    fn is_store_folder(&self, path: &Path) -> bool {
        path.parent() == Some(self.store.as_path())
            && path.file_name().is_some_and(|name| name != ".git")
            && path.is_dir()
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
    /// Watches the store's files of `data_dir`, reading `values` at the start, watched or not, then reloading them
    /// after each burst of events, on the Tokio runtime this runs on. A watcher that does not start is logged once, at
    /// `WARN`: a change the server does not make is then read at the next save, sync or restart alone. Outside a Tokio
    /// runtime, nothing can load at the start: each value is read at its first read.
    fn start(data_dir: &DataDir, values: Values) -> Self {
        let (sender, events) = mpsc::channel();
        let runtime = tokio::runtime::Handle::try_current();
        let folders = Folders {
            root: data_dir.root().to_owned(),
            store: data_dir.store().to_owned(),
            installed: data_dir.installed().to_owned(),
        };
        let notified = sender.clone();
        let (ready, watching) = watch::channel(false);
        let started = match &runtime {
            Ok(runtime) => {
                let (runtime, values, ready) = (runtime.clone(), values.clone(), ready.clone());

                std::thread::Builder::new()
                    .name("store-files".to_owned())
                    .spawn(move || {
                        // The reloads are quoll-cache's tasks, spawned on the server's runtime.
                        let _runtime = runtime.enter();

                        Self::run(&folders, &values, &runtime, notified, &events, &ready);
                    })
                    .map(drop)
            }
            Err(error) => Err(std::io::Error::other(error.to_string())),
        };

        if let Err(error) = started {
            Self::not_watched(&error);

            // The restart's reload, with no watcher.
            if let Ok(runtime) = runtime {
                runtime.spawn(async move {
                    values.reload().await;
                    ready.send_replace(true);
                });
            }
        }

        #[cfg(not(test))]
        drop(watching);

        Self {
            stop: sender,
            #[cfg(test)]
            watching,
        }
    }

    /// The watcher's thread: reads `values` at the start, watched or not, then reloads them after each burst of
    /// events, an error or a rescan included, until told to stop; and watches `app-store/` or `app-installed/` again
    /// once it appears, created or renamed into place.
    fn run(
        folders: &Folders,
        values: &Values,
        runtime: &tokio::runtime::Handle,
        notified: mpsc::Sender<Watched>,
        events: &mpsc::Receiver<Watched>,
        ready: &watch::Sender<bool>,
    ) {
        let watcher = Self::watcher(folders, notified);

        // The restart's reload, once the first watches are in place, or at once with none: what was written before
        // them, as `.env.global`, is read too.
        runtime.block_on(values.reload());
        ready.send_replace(true);

        let Some(mut watcher) = watcher else { return };

        while let Some(burst) = Self::burst(events) {
            let mut reloads = false;
            #[cfg(test)]
            let mut paths = Vec::new();

            for event in burst {
                if let Ok(event) = &event
                    && folders.is_in_git(event)
                {
                    continue;
                }

                reloads = true;
                #[cfg(test)]
                paths.push(
                    event
                        .as_ref()
                        .map(|event| event.paths.clone())
                        .unwrap_or_default(),
                );

                let Ok(event) = event else { continue };

                if Self::puts_in_place(event.kind) {
                    for path in &event.paths {
                        Self::appeared(&mut watcher, folders, path);
                    }
                }
            }

            if reloads {
                runtime.block_on(values.reload());

                #[cfg(test)]
                values
                    .reloaded_by
                    .lock()
                    .expect("no test panics with the lock")
                    .extend(paths);
            }
        }
    }

    /// The next burst of `events`: the first, then each that comes until [`BURST`] after it, as git writes hundreds of
    /// files in a pull. Those that come during the reload after it join the next. None once told to stop.
    fn burst(events: &mpsc::Receiver<Watched>) -> Option<Vec<notify::Result<Event>>> {
        let Ok(Watched::Event(first)) = events.recv() else {
            return None;
        };
        let until = Instant::now() + BURST;
        let mut burst = vec![first];

        loop {
            match events.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Watched::Event(event)) => burst.push(event),
                Ok(Watched::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => return None,
                Err(mpsc::RecvTimeoutError::Timeout) => return Some(burst),
            }
        }
    }

    /// notify's watcher of the data directory and of `app-store/` and `app-installed/`, once in place; none when it
    /// does not start, logged once.
    fn watcher(folders: &Folders, notified: mpsc::Sender<Watched>) -> Option<RecommendedWatcher> {
        // The core kinds alone: with the access events, each read of a file would reload the values.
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
            Err(error) => {
                Self::not_watched(&error);
                return None;
            }
        };

        // A data directory not there is not made, which is the operator's to mount.
        if let Err(error) = watcher.watch(&folders.root, RecursiveMode::NonRecursive) {
            Self::not_watched(&error);
            return None;
        }

        // Not there yet, each is watched once it appears, which the watch of the data directory sees.
        for folder in [&folders.store, &folders.installed] {
            Self::appeared(&mut watcher, folders, folder);
        }

        Some(watcher)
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

    /// Watches `path` when it is `app-store/`, a folder of it but `.git`, or `app-installed/`; `app-store/`'s folders
    /// with it. What was written in it before its watch was in place, as by a clone, is read by the reload after: at
    /// the start, once the first watches are in place; past it, by the reload of the burst of the event that put the
    /// folder in place, which this watch comes before. A folder not there is watched once it appears; a watch that
    /// fails otherwise, as past inotify's `max_user_watches`, is logged.
    fn appeared(watcher: &mut RecommendedWatcher, folders: &Folders, path: &Path) {
        let Some(mode) = folders.mode(path) else {
            return;
        };

        match watcher.watch(path, mode) {
            // Its folders there already, as in a store moved into place; one made later is seen by its watch.
            Ok(()) if path == folders.store => {
                for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
                    Self::appeared(watcher, folders, &entry.path());
                }
            }
            Ok(()) => {}
            Err(error) if Self::is_missing(&error) => {}
            Err(error) => tracing::warn!(
                folder = %path.display(),
                error = %Failure::chain(&error),
                "a folder of the store is not watched: a change the server does not make is read at the next \
                 save, sync or restart"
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
            "the store's files are not watched: a change the server does not make is read at the next save, \
             sync or restart"
        );
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use hangar_core::{Config, DataDir, Runtime, Store};

    use notify::RecursiveMode;

    use super::{Folders, StoreFiles};

    /// How long a change written outside the server takes to be seen, at most.
    const SEEN_WITHIN: Duration = Duration::from_secs(5);

    /// Waits until `check` holds, asked every 20 ms; panics, naming `what`, past [`SEEN_WITHIN`] of real time: on a
    /// clock paused, Tokio moves it on while a read waits on a blocking thread, and 5 s of it can pass in no time.
    pub(crate) async fn seen<F, Fut>(what: &str, mut check: F)
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = bool>,
    {
        let deadline = std::time::Instant::now() + SEEN_WITHIN;

        while !check().await {
            assert!(
                std::time::Instant::now() < deadline,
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
        std::fs::write(
            config.join("hangar.yml"),
            "categories: []\nusers:\n  - { name: Ana, email: ana@example.com }\n",
        )
        .expect("written");
        std::fs::write(dir.path().join(".env.global"), "TOKEN=1\n").expect("written");

        let files = files(&dir);

        files.watching().await;

        let first = (
            files.config().await.expect("read"),
            files.users().await.expect("read"),
            files.env().await.expect("read"),
            files.apps().await.expect("read"),
        );

        // As the requests of a signed-in user, each checking the users, and the calls that act.
        for _ in 0..1000 {
            assert!(Arc::ptr_eq(&first.0, &files.config().await.expect("read")));
            assert!(Arc::ptr_eq(&first.1, &files.users().await.expect("read")));
            assert!(Arc::ptr_eq(&first.2, &files.env().await.expect("read")));
            assert!(Arc::ptr_eq(&first.3, &files.apps().await.expect("read")));
        }

        // A read is no event: the marker made after them is the first that reloads the values.
        assert!(files.is_first_reload(&dir.path().join("marker")).await);
    }

    #[tokio::test]
    async fn reloads_nothing_for_what_git_writes_in_its_own_folder() {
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

        // None of them reloads the values, nor so wakes the crons: the marker made after them is the first.
        assert!(files.is_first_reload(&dir.path().join("marker")).await);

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
    async fn makes_no_data_directory_and_reads_one_made_after_the_start_at_the_next_change_alone() {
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

        // Not watched, it is no event: the value is kept, whatever the time.
        tokio::time::advance(Duration::from_secs(24 * 60 * 60)).await;

        assert!(categories(&files).await.is_empty(), "kept a day on");

        // As a sync, or the next save, says it.
        files.changed().await;

        assert_eq!(categories(&files).await, ["Late"]);
    }

    /// Asserts that `check` holds for 300 ms of real time, asked every 20 ms, naming `what`: on a clock paused, Tokio
    /// moves it on meanwhile, so that a timer of any length would have fired.
    async fn kept<F, Fut>(what: &str, mut check: F)
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = bool>,
    {
        let until = std::time::Instant::now() + Duration::from_millis(300);

        while std::time::Instant::now() < until {
            assert!(check().await, "{what} changed with no event");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn reads_no_fix_of_a_broken_hangar_yml_with_no_event_while_it_is_followed() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let store = dir.path().join("app-store");
        let file = store.join("config/hangar.yml");

        std::fs::create_dir_all(store.join(".git")).expect("created");
        write_config(&store, "Before");

        let files = unwatched(&dir);
        // Followed, as by the crons of the backups and the stats feed.
        let mut config = files.config_changes();
        let mut apps = files.apps_changes();

        assert!(config.next().await.expect("a state").is_ok());
        assert!(apps.next().await.expect("a state").is_ok());

        // Broken by hand, its event seen: its loads fail, the last whole values stand.
        std::fs::write(&file, "categories:\n  - { name: Cut").expect("written");
        files.changed().await;

        // Then fixed, with no event seen: no timer reads it, whatever the time.
        write_config(&store, "After");
        tokio::time::advance(Duration::from_secs(24 * 60 * 60)).await;

        kept("hangar.yml", || async {
            categories(&files).await == ["Before"]
        })
        .await;

        // As a sync, or the next save, says it.
        files.changed().await;

        assert_eq!(categories(&files).await, ["After"]);
    }

    /// The store's files of the data directory at `dir`, not watched, as on a mount that sends no event.
    fn unwatched(dir: &tempfile::TempDir) -> StoreFiles {
        let data_dir = DataDir::new(dir.path()).expect("a data directory");

        StoreFiles::unwatched(Store::new(String::new(), data_dir, Runtime::new()))
    }

    #[tokio::test]
    async fn keeps_the_last_whole_value_of_each_file_while_it_is_written() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let config = dir.path().join("app-store/config/hangar.yml");
        let env = dir.path().join(".env.global");

        std::fs::create_dir_all(dir.path().join("app-store/.git")).expect("created");
        write_config(&dir.path().join("app-store"), "Whole");
        std::fs::write(
            &config,
            format!(
                "{}users:\n  - {{ name: Ana, email: ana@example.com }}\n",
                std::fs::read_to_string(&config).expect("read")
            ),
        )
        .expect("written");
        std::fs::write(&env, "TOKEN=1\n").expect("written");

        let files = unwatched(&dir);
        // The values once reloaded, as the watcher's event of each write reloads them.
        let whole = || async {
            files.changed().await;

            (
                files
                    .config()
                    .await
                    .expect("read")
                    .categories
                    .iter()
                    .map(|category| category.name.clone())
                    .collect::<Vec<_>>(),
                files.users().await.expect("read").len(),
                files.apps().await.expect("read").config.categories.len(),
                files.env().await.expect("read").get("TOKEN").cloned(),
            )
        };
        let first = whole().await;

        assert_eq!(
            first,
            (vec!["Whole".to_owned()], 1, 1, Some("1".to_owned()))
        );

        // As git leaves them in a pull, and an editor as it saves: not there, empty, then cut short.
        std::fs::remove_file(&config).expect("removed");
        std::fs::remove_file(&env).expect("removed");
        assert_eq!(whole().await, first, "not there");

        std::fs::write(&config, "").expect("written");
        std::fs::write(&env, "").expect("written");
        assert_eq!(whole().await, first, "empty");

        std::fs::write(&config, "categories:\n  - { name: Cut").expect("written");
        assert_eq!(whole().await, first, "cut short");

        // Whole again: read.
        write_config(&dir.path().join("app-store"), "Next");
        std::fs::write(&env, "TOKEN=2\n").expect("written");
        assert_eq!(
            whole().await,
            (vec!["Next".to_owned()], 0, 1, Some("2".to_owned()))
        );
    }

    #[tokio::test]
    async fn reads_hangar_yml_once_for_the_apps_and_its_value_so_that_the_apps_never_go_back_to_an_older_one()
     {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let store = dir.path().join("app-store");

        std::fs::create_dir_all(store.join(".git")).expect("created");
        write_config(&store, "X");

        // Unwatched: a change made outside the server is seen at its reload alone, as the watcher's event makes it.
        let files = unwatched(&dir);
        let apps_categories = || async {
            files.changed().await;
            files
                .apps()
                .await
                .expect("read")
                .config
                .categories
                .iter()
                .map(|category| category.name.clone())
                .collect::<Vec<_>>()
        };

        assert_eq!(
            categories(&files).await,
            ["X"],
            "the crons of the backups read X"
        );
        assert_eq!(apps_categories().await, ["X"]);

        write_config(&store, "Y");
        assert_eq!(apps_categories().await, ["Y"], "edited by hand");
        assert_eq!(
            categories(&files).await,
            ["Y"],
            "hangar.yml's value with the apps"
        );

        // As a write leaves it: the apps keep the last whole one, never the one before.
        std::fs::write(store.join("config/hangar.yml"), "").expect("written");
        assert_eq!(apps_categories().await, ["Y"], "being written");
        assert_eq!(categories(&files).await, ["Y"]);
    }

    /// Writes the app `id` of the store at `store`, its `compose.yml` holding `compose`.
    fn write_app(store: &std::path::Path, id: &str, compose: &str) {
        let folder = store.join("store").join(id);

        std::fs::create_dir_all(&folder).expect("created");
        std::fs::write(folder.join("compose.yml"), compose).expect("written");
    }

    /// The ids and names of the store's apps once reloaded, as the watcher's event of a write reloads them, or the last
    /// whole read.
    async fn reloaded_apps(files: &StoreFiles) -> Vec<(String, String)> {
        files.changed().await;
        files
            .apps()
            .await
            .expect("read")
            .all
            .iter()
            .map(|app| (app.id.clone(), app.name.clone()))
            .collect()
    }

    #[tokio::test]
    async fn lists_the_apps_of_a_store_cloned_with_no_hangar_yml_or_an_empty_one() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let store = dir.path().join("app-store");

        std::fs::create_dir_all(store.join(".git")).expect("created");
        write_app(&store, "alpha", "services: {}\n");

        let files = unwatched(&dir);
        let alpha = vec![("alpha".to_owned(), "Alpha".to_owned())];

        assert_eq!(reloaded_apps(&files).await, alpha, "no hangar.yml");
        assert_eq!(*files.apps().await.expect("read").config, Config::default());

        std::fs::create_dir_all(store.join("config")).expect("created");
        std::fs::write(store.join("config/hangar.yml"), "").expect("written");

        assert_eq!(reloaded_apps(&files).await, alpha, "an empty one");
    }

    #[tokio::test]
    async fn lists_the_apps_that_read_while_another_never_did() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let store = dir.path().join("app-store");

        std::fs::create_dir_all(store.join(".git")).expect("created");
        write_config(&store, "Apps");
        write_app(&store, "alpha", "services: {}\n");
        std::fs::create_dir_all(store.join("store/beta")).expect("created");

        // Skipped, as the core does, with no whole read before it.
        assert_eq!(
            reloaded_apps(&unwatched(&dir)).await,
            [("alpha".to_owned(), "Alpha".to_owned())]
        );
    }

    #[tokio::test]
    async fn skips_an_app_whose_compose_yml_does_not_read_and_keeps_the_others_current() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let store = dir.path().join("app-store");
        let beta = store.join("store/beta/compose.yml");
        let alpha = vec![("alpha".to_owned(), "Alpha".to_owned())];

        std::fs::create_dir_all(store.join(".git")).expect("created");
        write_config(&store, "Apps");
        write_app(&store, "alpha", "services: {}\n");
        write_app(&store, "beta", "services: {}\n");

        let files = unwatched(&dir);

        assert_eq!(reloaded_apps(&files).await.len(), 2);

        // Not there, empty, then not loading, for good say: skipped, the others listed.
        std::fs::remove_file(&beta).expect("removed");
        assert_eq!(reloaded_apps(&files).await, alpha, "not there");

        std::fs::write(&beta, "").expect("written");
        assert_eq!(reloaded_apps(&files).await, alpha, "empty");

        std::fs::write(&beta, "services: [").expect("written");
        assert_eq!(reloaded_apps(&files).await, alpha, "not loading");

        // hangar.yml stays current meanwhile.
        write_config(&store, "Edited");

        files.changed().await;

        let apps = files.apps().await.expect("read");

        assert_eq!(apps.config.categories[0].name, "Edited");

        std::fs::write(&beta, "x-hangar:\n  name: Bêta\nservices: {}\n").expect("written");
        assert_eq!(
            reloaded_apps(&files).await,
            [
                ("alpha".to_owned(), "Alpha".to_owned()),
                ("beta".to_owned(), "Bêta".to_owned())
            ],
            "read again"
        );
    }

    #[tokio::test]
    async fn lists_the_apps_of_store_whenever_it_is_there() {
        let dir = tempfile::tempdir().expect("a temporary directory");

        // No `.git`, as a store copied by hand.
        write_app(&dir.path().join("app-store"), "alpha", "services: {}\n");

        assert_eq!(
            reloaded_apps(&unwatched(&dir)).await,
            [("alpha".to_owned(), "Alpha".to_owned())]
        );
    }

    #[test]
    fn watches_the_folders_of_app_store_whole_but_git() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let store = dir.path().join("app-store");
        let folders = Folders {
            root: dir.path().to_owned(),
            store: store.clone(),
            installed: dir.path().join("app-installed"),
        };

        for folder in [".git", "store", "config"] {
            std::fs::create_dir_all(store.join(folder)).expect("created");
        }
        std::fs::write(store.join("README.md"), "").expect("written");

        assert_eq!(folders.mode(&store), Some(RecursiveMode::NonRecursive));
        assert_eq!(folders.mode(&store.join(".git")), None, "git's own");
        assert_eq!(
            folders.mode(&store.join("store")),
            Some(RecursiveMode::Recursive)
        );
        assert_eq!(
            folders.mode(&store.join("config")),
            Some(RecursiveMode::Recursive)
        );
        assert_eq!(folders.mode(&store.join("README.md")), None, "a file");
        assert_eq!(folders.mode(&store.join("store/alpha")), None, "within one");
    }

    #[tokio::test]
    async fn sees_a_change_in_a_folder_of_the_store_made_after_its_watch() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let store = dir.path().join("app-store");

        std::fs::create_dir_all(store.join(".git")).expect("created");
        write_config(&store, "Apps");

        let files = files(&dir);

        files.watching().await;
        assert!(files.apps().await.expect("read").all.is_empty());

        // `store/` made, its event seen and its reload over: what is written in it next only its own watch sees.
        let made = store.join("store");

        std::fs::create_dir(&made).expect("created");
        seen("the event of store/", || async {
            files
                .values
                .reloaded_by
                .lock()
                .expect("no test panics with the lock")
                .iter()
                .any(|paths| paths.contains(&made))
        })
        .await;
        tokio::time::sleep(super::BURST * 3).await;

        write_app(&store, "alpha", "services: {}\n");

        seen(
            "an app written in a folder of the store made after its watch",
            || async { files.apps().await.is_ok_and(|apps| apps.all.len() == 1) },
        )
        .await;
    }

    #[tokio::test]
    async fn gives_none_before_the_store_is_cloned() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let files = unwatched(&dir);

        assert_eq!(*files.config().await.expect("read"), Config::default());
        assert!(files.users().await.expect("read").is_empty());
        assert!(files.env().await.expect("read").is_empty());
        assert!(files.apps().await.expect("read").all.is_empty());
    }

    #[tokio::test]
    async fn reads_a_write_of_the_server_once_it_awaited_the_change() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let files = unwatched(&dir);

        write_config(&dir.path().join("app-store"), "Before");
        assert_eq!(categories(&files).await, ["Before"]);

        write_config(&dir.path().join("app-store"), "After");
        files.changed().await;

        assert_eq!(categories(&files).await, ["After"]);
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

    /// Writes a `hangar.yml` of one category, `category`, and one user, `user`, in the store at `store`.
    fn write_config_and_user(store: &std::path::Path, category: &str, user: &str) {
        write_config(store, category);

        let file = store.join("config/hangar.yml");
        let config = std::fs::read_to_string(&file).expect("read");

        std::fs::write(
            &file,
            format!("{config}users:\n  - {{ name: {user}, email: {user}@example.com }}\n"),
        )
        .expect("written");
    }

    /// The names of the users of `files`; none while they cannot be read.
    async fn user_names(files: &StoreFiles) -> Vec<String> {
        files.users().await.map_or_else(
            |_| Vec::new(),
            |users| users.iter().map(|user| user.name.clone()).collect(),
        )
    }

    #[tokio::test]
    async fn reads_no_hangar_yml_again_at_the_first_read_of_the_apps() {
        use futures::FutureExt;

        let dir = tempfile::tempdir().expect("a temporary directory");
        let store = dir.path().join("app-store");

        std::fs::create_dir_all(store.join(".git")).expect("created");
        write_config_and_user(&store, "X", "Ana");

        let files = unwatched(&dir);
        // Followed from the start, as by the crons of the backups.
        let mut crons = files.config_changes();

        assert!(crons.next().await.expect("a state").is_ok());

        // Edited by hand, with no event; then a page reads the apps for the first time.
        write_config_and_user(&store, "Y", "Bob");
        files.apps().await.expect("the apps");

        assert_eq!(
            categories(&files).await,
            ["X"],
            "hangar.yml read again by the apps"
        );
        assert!(
            crons.next().now_or_never().is_none(),
            "the crons told of a hand edit at a page view"
        );
    }

    #[tokio::test]
    async fn reloads_no_hangar_yml_at_a_read_of_apps_that_fail_and_keeps_its_users_with_it() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let store = dir.path().join("app-store");

        std::fs::create_dir_all(store.join(".git")).expect("created");
        write_config_and_user(&store, "X", "Ana");
        // An `app-installed/` that cannot be listed, a link to itself, for any user: the apps have no value.
        std::os::unix::fs::symlink("app-installed", dir.path().join("app-installed"))
            .expect("linked");

        let files = unwatched(&dir);

        assert_eq!(categories(&files).await, ["X"]);
        assert_eq!(user_names(&files).await, ["Ana"]);
        assert!(
            files.apps().await.is_err(),
            "app-installed/ cannot be listed"
        );

        // Edited by hand, with no event; then three pages read the apps, each a load.
        write_config_and_user(&store, "Y", "Bob");

        for _ in 0..3 {
            assert!(files.apps().await.is_err());
        }

        assert_eq!(
            (categories(&files).await, user_names(&files).await),
            (vec!["X".to_owned()], vec!["Ana".to_owned()])
        );
    }

    #[tokio::test]
    async fn warns_of_each_file_of_a_broken_hangar_yml_with_none_kept_and_not_of_the_apps() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let store = dir.path().join("app-store");

        // Broken at the clone: the sync stopped before it wrote `.env.global`.
        std::fs::create_dir_all(store.join("config")).expect("created");
        std::fs::create_dir_all(store.join(".git")).expect("created");
        std::fs::write(
            store.join("config/hangar.yml"),
            "categories:\n  - { name: Cut",
        )
        .expect("written");

        let files = unwatched(&dir);
        let log = crate::failure::tests::Captured::default();
        let _log = tracing::subscriber::set_default(log.subscriber());

        files.changed().await;

        let warns = log
            .text()
            .lines()
            .filter(|line| line.contains("WARN"))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let values = warns
            .iter()
            .filter_map(|line| line.split("value=").nth(1))
            .filter_map(|rest| rest.split('"').nth(1))
            .collect::<Vec<_>>();

        assert_eq!(
            values,
            ["hangar.yml", "the users of hangar.yml", ".env.global"],
            "the apps' failure is hangar.yml's: {warns:#?}"
        );
        assert!(
            warns
                .iter()
                .all(|line| line.contains("each read tries the file again")),
            "{warns:#?}"
        );
    }

    #[tokio::test]
    async fn warns_of_each_failed_load_whether_or_not_a_whole_value_stands() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let env = dir.path().join(".env.global");

        // A store cloned outside the server, with no `.env.global` yet: its readers get no variable.
        std::fs::create_dir_all(dir.path().join("app-store/.git")).expect("created");
        write_config(&dir.path().join("app-store"), "X");

        let files = unwatched(&dir);
        let log = crate::failure::tests::Captured::default();
        let _log = tracing::subscriber::set_default(log.subscriber());
        let warns = |log: &crate::failure::tests::Captured| {
            log.text()
                .lines()
                .filter(|line| line.contains("WARN"))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };

        files.changed().await;

        assert!(files.env().await.expect("read").is_empty());
        let first = warns(&log);
        assert_eq!(first.len(), 1, "{first:#?}");
        assert!(
            first[0].contains(r#"value=".env.global""#)
                && first[0].contains("each read tries the file again")
                && !first[0].contains("is kept"),
            "{first:#?}"
        );

        // Read whole, then removed: its last whole value stands, which the same words say.
        std::fs::write(&env, "TOKEN=1\n").expect("written");
        files.changed().await;
        std::fs::remove_file(&env).expect("removed");
        files.changed().await;

        assert_eq!(
            files
                .env()
                .await
                .expect("read")
                .get("TOKEN")
                .map(String::as_str),
            Some("1")
        );
        let all = warns(&log);
        assert_eq!(all.len(), 2, "{all:#?}");
        assert!(
            all[1].contains("its readers keep its last whole value"),
            "{all:#?}"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_reader_during_reloads_that_fail_gets_what_it_gets_alone() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let dir = tempfile::tempdir().expect("a temporary directory");

        std::fs::create_dir_all(dir.path().join("app-store/.git")).expect("created");
        write_config(&dir.path().join("app-store"), "X");

        let files = unwatched(&dir);

        files.changed().await;

        let stop = Arc::new(AtomicBool::new(false));
        let mut readers = Vec::new();

        // GET /api/env and a batch's secrets, while each reload's load of `.env.global` fails with none kept.
        for _ in 0..4 {
            let (files, stop) = (files.clone(), Arc::clone(&stop));

            readers.push(tokio::spawn(async move {
                let mut failed = Vec::new();

                while !stop.load(Ordering::Relaxed) {
                    if let Err(error) = files.env().await {
                        failed.push(error.to_string());
                    }
                    tokio::task::yield_now().await;
                }

                failed
            }));
        }

        for _ in 0..200 {
            files.changed().await;
        }
        stop.store(true, Ordering::Relaxed);

        let mut failed = Vec::new();

        for reader in readers {
            failed.extend(reader.await.expect("joined"));
        }

        assert!(
            failed.is_empty(),
            "{} reads failed: {:?}",
            failed.len(),
            failed.first()
        );
    }

    #[tokio::test]
    async fn the_apps_rest_on_the_hangar_yml_of_the_same_watcher_event() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let store = dir.path().join("app-store");

        std::fs::create_dir_all(store.join(".git")).expect("created");
        write_config(&store, "C");

        let files = files(&dir);

        files.watching().await;

        let mut older = Vec::new();

        for n in 0..20 {
            let name = format!("C{n}");

            write_config(&store, &name);
            seen("hangar.yml edited by hand", || async {
                categories(&files).await == [name.clone()]
            })
            .await;
            // Its event's reload over, the apps' load included: the marker's event is taken after it.
            files
                .is_first_reload(&dir.path().join(format!("marker-{n}")))
                .await;

            if files.apps().await.expect("the apps").config.categories[0].name != name {
                older.push(name);
            }
        }

        assert!(
            older.is_empty(),
            "apps on an older hangar.yml than their event's: {older:?}"
        );
    }

    #[tokio::test]
    async fn reads_every_value_at_the_start_with_no_watcher_and_no_file_at_a_first_read() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let root = dir.path().join("data");
        let files = StoreFiles::new(Store::new(
            String::new(),
            DataDir::new(&root).expect("a data directory"),
            Runtime::new(),
        ));

        // The watcher gave up on a data directory not there, and the values were read.
        files.watching().await;

        let store = root.join("app-store");

        std::fs::create_dir_all(store.join(".git")).expect("created");
        write_config_and_user(&store, "Late", "Ana");

        assert_eq!(
            (
                user_names(&files).await,
                categories(&files).await,
                files
                    .apps()
                    .await
                    .expect("the apps")
                    .config
                    .categories
                    .len()
            ),
            (Vec::<String>::new(), Vec::<String>::new(), 0),
            "a first read at a request read the file"
        );
    }
}
