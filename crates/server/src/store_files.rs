//! The store's files as the server reads them: `hangar.yml` parsed, its users, the variables of `.env.global`, and the
//! store's apps. Each is one value of quoll-cache, loaded at its first read and kept until Hangar writes the file,
//! which invalidates it: the next read loads it again. Every reader of the server takes them from here. Two stay on the
//! disk: the editor of `hangar.yml`, which shows the file as it is written, and compose's batch, which checks the apps
//! asked against the links of `app-installed/`, what compose runs. The core reads the disk for the writes it makes. A
//! file edited by hand on the disk is read again after the next save or sync of the store, or a restart of the server.

use std::collections::BTreeMap;
use std::error::Error as StdError;
use std::sync::Arc;

use hangar_api::ErrorCode;
use hangar_core::{Config, Runtime, Store, StoreApp, StoreError, User};
use quoll_cache::Cache;

use crate::Settings;
use crate::failure::Failure;

/// `hangar.yml`, its users, `.env.global` and the store's apps, each kept until Hangar writes it. A clone reads and
/// invalidates the same values.
#[derive(Debug, Clone)]
pub(crate) struct StoreFiles {
    config: Cache<Arc<Config>>,
    users: Cache<Arc<[User]>>,
    env: Cache<Arc<BTreeMap<String, String>>>,
    apps: Cache<Arc<Vec<StoreApp>>>,
}

/// What the load of `.env.global` gives while there is none: a failure, which quoll-cache does not keep, so that the
/// file the first compose command creates is read at the next read; its readers take it as no variable.
#[derive(Debug, thiserror::Error)]
#[error(".env.global is not there yet")]
struct NoEnv;

/// What a load of a file fails with: the store's error, or the one of a value it waited for.
type LoadFailure = Box<dyn StdError + Send + Sync>;

impl StoreFiles {
    /// The files of the store of `settings`, read with `runtime`. Nothing is read before a value is.
    pub(crate) fn of(settings: &Settings, runtime: Runtime) -> Self {
        Self::new(Store::new(
            settings.store_url.clone(),
            settings.data_dir.clone(),
            runtime,
        ))
    }

    /// The files of `store`. Nothing is read before a value is.
    pub(crate) fn new(store: Store<Runtime>) -> Self {
        let store = Arc::new(store);
        let config: Cache<Arc<Config>> =
            Cache::builder()
                .source(&store)
                .build(|store: Arc<Store<Runtime>>, _| async move {
                    store.config().await.map(Arc::new)
                });
        let users: Cache<Arc<[User]>> = Cache::builder()
            .source(&store)
            .build(|store: Arc<Store<Runtime>>, _| async move { Self::read_users(&store).await });
        let env: Cache<Arc<BTreeMap<String, String>>> = Cache::builder()
            .source(&store)
            .build(|store: Arc<Store<Runtime>>, _| async move { Self::read_env(&store).await });
        // An app the store shares is no app: the apps read `hangar.yml` from its value.
        let apps: Cache<Arc<Vec<StoreApp>>> =
            Cache::builder().source(&(store, config.clone())).build(
                |(store, config): (Arc<Store<Runtime>>, Cache<Arc<Config>>), _| async move {
                    if !store.is_installed().await {
                        return Ok(Arc::new(Vec::new()));
                    }

                    let config = config.get().await?;

                    Ok::<_, LoadFailure>(Arc::new(store.apps_with(&config).await?))
                },
            );

        Self {
            config,
            users,
            env,
            apps,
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
        self.config.get().await
    }

    /// The users `hangar.yml` lists, with no hash of the environment filled in.
    ///
    /// # Errors
    ///
    /// When the file cannot be read, or its users are wrong.
    pub(crate) async fn users(&self) -> Result<Arc<[User]>, quoll_cache::Error> {
        self.users.get().await
    }

    /// The variables of `.env.global`, none while it is not there.
    ///
    /// # Errors
    ///
    /// When it is there but cannot be read.
    pub(crate) async fn env(&self) -> Result<Arc<BTreeMap<String, String>>, quoll_cache::Error> {
        match self.env.get().await {
            Err(error) if error.downcast_ref::<NoEnv>().is_some() => Ok(Arc::default()),
            read => read,
        }
    }

    /// The store's apps, none before it is cloned.
    ///
    /// # Errors
    ///
    /// When `hangar.yml`, `store/` or `app-installed/` cannot be read.
    pub(crate) async fn apps(&self) -> Result<Arc<Vec<StoreApp>>, quoll_cache::Error> {
        self.apps.get().await
    }

    /// The store's apps that are installed.
    ///
    /// # Errors
    ///
    /// As [`apps`](Self::apps).
    pub(crate) async fn installed_apps(&self) -> Result<Vec<StoreApp>, quoll_cache::Error> {
        Ok(self
            .apps()
            .await?
            .iter()
            .filter(|app| app.installed)
            .cloned()
            .collect())
    }

    /// Says that `hangar.yml` was written, saved or pulled: it is read again, its users, and the apps, which it lists
    /// as shared or not.
    pub(crate) fn config_changed(&self) {
        self.config.invalidate();
        self.users.invalidate();
        self.apps.invalidate();
    }

    /// Says that `.env.global` was written, by its editor, or seeded by a sync, an install or a deploy: it is read
    /// again.
    pub(crate) fn env_changed(&self) {
        self.env.invalidate();
    }

    /// Says that the store's apps may have changed, by a sync, the editor, an install or an uninstall: they are read
    /// again.
    pub(crate) fn apps_changed(&self) {
        self.apps.invalidate();
    }

    /// The store's error that `error` carries, through the read of `hangar.yml` that the apps' load waited for.
    pub(crate) fn store_error(error: &quoll_cache::Error) -> Option<&StoreError> {
        error.downcast_ref::<StoreError>().or_else(|| {
            error
                .downcast_ref::<quoll_cache::Error>()
                .and_then(Self::store_error)
        })
    }

    /// The code of `error`, a read of a file of the store that failed: for an invalid `hangar.yml`, its field at fault;
    /// else `failed`, once `error` is logged whole.
    pub(crate) fn code(failed: ErrorCode, error: &quoll_cache::Error) -> ErrorCode {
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
