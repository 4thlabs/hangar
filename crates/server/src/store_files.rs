//! The store's files that the server reads at each request and writes itself: `hangar.yml`, parsed, the variables of
//! `.env.global`, and the store's apps. Each is one value of quoll-cache, loaded at its first read and kept until
//! Hangar writes the file, which invalidates it: the next read loads it again. A file edited by hand on the disk is read
//! again after the next save or sync of the store, or a restart of the server.

use std::collections::BTreeMap;
use std::error::Error as StdError;
use std::sync::Arc;

use hangar_api::ErrorCode;
use hangar_core::{Config, Runtime, Store, StoreApp, StoreError};
use quoll_cache::Cache;

use crate::Settings;
use crate::failure::Failure;

/// `hangar.yml`, `.env.global` and the store's apps, each kept until Hangar writes it. A clone reads and invalidates the
/// same values.
#[derive(Debug, Clone)]
pub(crate) struct StoreFiles {
    config: Cache<Arc<Config>>,
    env: Cache<Arc<BTreeMap<String, String>>>,
    apps: Cache<Arc<Vec<StoreApp>>>,
}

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
        let env: Cache<Arc<BTreeMap<String, String>>> =
            Cache::builder()
                .source(&store)
                .build(|store: Arc<Store<Runtime>>, _| async move {
                    store.env().read().await.map(Arc::new)
                });
        // An app the store shares is no app: the apps read `hangar.yml` from its value.
        let apps: Cache<Arc<Vec<StoreApp>>> =
            Cache::builder().source(&(store, config.clone())).build(
                |(store, config): (Arc<Store<Runtime>>, Cache<Arc<Config>>), _| async move {
                    if !store.is_installed().await {
                        return Ok(Arc::new(Vec::new()));
                    }

                    let config = config.get().await?;

                    Ok::<_, Box<dyn StdError + Send + Sync>>(Arc::new(
                        store.apps_with(&config).await?,
                    ))
                },
            );

        Self { config, env, apps }
    }

    /// `hangar.yml`, parsed.
    ///
    /// # Errors
    ///
    /// When it cannot be read, or does not parse: the store's error, in [`code`](Self::code).
    pub(crate) async fn config(&self) -> Result<Arc<Config>, quoll_cache::Error> {
        self.config.get().await
    }

    /// The variables of `.env.global`, none when it does not exist.
    ///
    /// # Errors
    ///
    /// When it exists but cannot be read.
    pub(crate) async fn env(&self) -> Result<Arc<BTreeMap<String, String>>, quoll_cache::Error> {
        self.env.get().await
    }

    /// The store's apps, none before it is cloned.
    ///
    /// # Errors
    ///
    /// When `hangar.yml`, `store/` or `app-installed/` cannot be read.
    pub(crate) async fn apps(&self) -> Result<Arc<Vec<StoreApp>>, quoll_cache::Error> {
        self.apps.get().await
    }

    /// Says that `hangar.yml` was written, saved or pulled: it is read again, and the apps with it, which it lists as
    /// shared or not.
    pub(crate) fn config_changed(&self) {
        self.config.invalidate();
        self.apps.invalidate();
    }

    /// Says that `.env.global` was written: it is read again.
    pub(crate) fn env_changed(&self) {
        self.env.invalidate();
    }

    /// Says that the store's apps may have changed, by a sync, the editor, an install or an uninstall: they are read
    /// again.
    pub(crate) fn apps_changed(&self) {
        self.apps.invalidate();
    }

    /// The code of `error`, a read of a file of the store that failed: for an invalid `hangar.yml`, its field at fault;
    /// else `failed`, once `error` is logged whole.
    pub(crate) fn code(failed: ErrorCode, error: &quoll_cache::Error) -> ErrorCode {
        match error.downcast_ref::<StoreError>() {
            Some(error) => Failure::store_code(failed, error),
            None => Failure::logged_code(failed, error),
        }
    }
}
