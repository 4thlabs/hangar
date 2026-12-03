//! The routes of the group `Config`: the store's `hangar.yml`, read and saved as it is written.

use hangar_api::{ConfigServer, ConfigSource, ErrorCode};
use hangar_core::{StoreError, User};
use quoll::{Response, Result};

use crate::App;
use crate::auth::SignedIn;
use crate::failure::Failure;

impl ConfigServer for App {
    async fn read(&self, _: &SignedIn) -> Result<Response<ConfigSource>> {
        let source = self
            .store
            .store
            .config_source()
            .await
            .map_err(|error| Failure::logged(ErrorCode::ConfigUnreadable, &error))?;

        Ok(Response::new(ConfigSource { source }))
    }

    async fn save(&self, _: &SignedIn, config: ConfigSource) -> Result<Response<()>> {
        // The users too, which the store's own check leaves to the server: with a user wrong, the last whole list would
        // stand, a user removed in the same save included.
        if let Err(error) = User::list(&config.source) {
            return Err(Failure::config(&error).into());
        }

        let _change = self.store.change().await?;

        match self.store.store.save_config(&config.source).await {
            Ok(_) => {
                // It links the apps it lists, and files them in other categories, and declares the backups: the store's
                // files are read again, the crons of the backups told.
                self.store.installed_changed().await;

                Ok(Response::new(()))
            }
            // The user's to fix: the field at fault, as the editor shows it under the file.
            Err(StoreError::Config { source, .. }) => Err(Failure::config(&source).into()),
            Err(StoreError::NotInstalled) => Err(ErrorCode::StoreNotInstalled.into()),
            Err(
                error @ (StoreError::DataDirNotSet
                | StoreError::NotUtf8 { .. }
                | StoreError::Io { .. }
                | StoreError::Git { .. }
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
                | StoreError::Unchecked { .. }),
            ) => Err(Failure::logged(ErrorCode::ConfigSaveFailed, &error)),
        }
    }
}
