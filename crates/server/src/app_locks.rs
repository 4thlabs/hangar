//! The installed apps that a command holds, a compose batch over them, an install or an uninstall of one, a backup
//! that stops its services, or a deploy or a removal of its stack, so that two never run on one app at once, and the
//! store's sync, which no batch runs beside. An app's stack is apart from its compose project: a compose batch and a
//! deploy of its stack run on one app at once, an uninstall, which removes both, beside neither.
//! An uninstall's `down` then its unlink, with an `up` of a batch between them, would leave a stack running that no
//! installed app manages; a sync pulls and links the files a batch's compose reads; an `up` while a backup has stopped
//! the services would zip a live database, and a `down` would make its start fail.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

use hangar_api::ErrorCode;

/// The apps held, each by one command at a time, and whether a sync runs, read and changed together. Shared by the
/// store and compose: `App` holds it in an `Arc`.
#[derive(Debug, Default)]
pub(crate) struct AppLocks {
    state: Mutex<Held>,
}

/// What is held.
#[derive(Debug, Default)]
struct Held {
    /// The apps the compose batches hold.
    batches: BTreeSet<String>,
    /// The apps an install or an uninstall holds.
    changes: BTreeSet<String>,
    /// The apps a backup that stops their services holds.
    backups: BTreeSet<String>,
    /// The apps whose stack a deploy or a removal holds.
    stacks: BTreeSet<String>,
    /// Whether a sync of the store runs.
    is_syncing: bool,
}

/// Who holds an app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holder {
    /// A compose batch.
    Batch,
    /// An install or an uninstall.
    Change,
    /// A backup that stops the services.
    Backup,
    /// A deploy or a removal of the app's stack.
    Stack,
}

/// The apps a command holds, until it is dropped.
#[derive(Debug)]
pub(crate) struct AppClaim {
    locks: Arc<AppLocks>,
    holder: Holder,
    apps: Vec<String>,
}

/// A sync of the store, which no batch runs beside, until it is dropped.
#[derive(Debug)]
pub(crate) struct SyncClaim {
    locks: Arc<AppLocks>,
}

impl AppLocks {
    /// Holds each of `apps` for a compose batch, all of them or none.
    ///
    /// # Errors
    ///
    /// A 409, `compose.app_busy`, naming the first app another command holds, or the first app while a sync of the
    /// store runs; none is held then.
    pub(crate) fn claim_batch<'a>(
        self: &Arc<Self>,
        apps: impl IntoIterator<Item = &'a str>,
    ) -> Result<AppClaim, ErrorCode> {
        let apps = Self::sorted(apps);
        let mut held = self.held();
        let busy = if held.is_syncing {
            apps.first()
        } else {
            apps.iter().find(|app| held.holds(app))
        };

        if let Some(busy) = busy {
            tracing::warn!(app = %busy, is_syncing = held.is_syncing, "a compose batch was refused: its app is busy");

            return Err(ErrorCode::AppBusy { app: busy.clone() });
        }

        held.batches.extend(apps.iter().cloned());

        Ok(self.claimed(Holder::Batch, apps))
    }

    /// Holds, for a compose batch, each of `apps` that no other command holds, and gives the others, by name: the
    /// update of the night skips them, where a batch of the page is refused whole.
    ///
    /// # Errors
    ///
    /// A 409, `compose.app_busy`, naming the first app while a sync of the store runs; none is held then.
    pub(crate) fn claim_free<'a>(
        self: &Arc<Self>,
        apps: impl IntoIterator<Item = &'a str>,
    ) -> Result<(AppClaim, Vec<String>), ErrorCode> {
        let apps = Self::sorted(apps);
        let mut held = self.held();

        if held.is_syncing
            && let Some(first) = apps.first()
        {
            tracing::warn!(app = %first, "a compose batch was refused: a sync of the store runs");

            return Err(ErrorCode::AppBusy { app: first.clone() });
        }

        let (busy, free): (Vec<String>, Vec<String>) =
            apps.into_iter().partition(|app| held.holds(app));

        held.batches.extend(free.iter().cloned());

        Ok((self.claimed(Holder::Batch, free), busy))
    }

    /// Holds `app` for its install or its uninstall, which take their turn with a sync of the store apart.
    ///
    /// # Errors
    ///
    /// A 409, `compose.app_busy`, when another command holds it.
    pub(crate) fn claim_change(self: &Arc<Self>, app: &str) -> Result<AppClaim, ErrorCode> {
        let mut held = self.held();

        if held.holds(app) || held.stacks.contains(app) {
            tracing::warn!(%app, "an install or an uninstall was refused: another command holds its app");

            return Err(ErrorCode::AppBusy {
                app: app.to_owned(),
            });
        }

        held.changes.insert(app.to_owned());

        Ok(self.claimed(Holder::Change, vec![app.to_owned()]))
    }

    /// Holds `app` for a backup that stops its services, from before it reads which run to after it starts them again.
    /// A sync of the store does not wait for it, nor it for a sync: a backup may run for hours.
    ///
    /// # Errors
    ///
    /// A 409, `compose.app_busy`, when another command holds it.
    pub(crate) fn claim_backup(self: &Arc<Self>, app: &str) -> Result<AppClaim, ErrorCode> {
        let mut held = self.held();

        if held.holds(app) {
            tracing::warn!(%app, "a backup was refused: another command holds its app");

            return Err(ErrorCode::AppBusy {
                app: app.to_owned(),
            });
        }

        held.backups.insert(app.to_owned());

        Ok(self.claimed(Holder::Backup, vec![app.to_owned()]))
    }

    /// Holds `app` for a deploy or a removal of its stack, which no install or uninstall of the app, other deploy or
    /// removal of it, nor sync of the store, whose pull changes the files a deploy reads, runs beside; a compose batch
    /// or a backup of its compose project does.
    ///
    /// # Errors
    ///
    /// A 409, `compose.app_busy`, when an install, an uninstall, a deploy or a removal holds it, or a sync runs.
    pub(crate) fn claim_stack(self: &Arc<Self>, app: &str) -> Result<AppClaim, ErrorCode> {
        let mut held = self.held();

        if held.is_syncing || held.changes.contains(app) || held.stacks.contains(app) {
            tracing::warn!(%app, is_syncing = held.is_syncing, "a stack's deploy or removal was refused: its app is busy");

            return Err(ErrorCode::AppBusy {
                app: app.to_owned(),
            });
        }

        held.stacks.insert(app.to_owned());

        Ok(self.claimed(Holder::Stack, vec![app.to_owned()]))
    }

    /// Marks a sync of the store running, which no batch, deploy or removal of a stack runs beside; a backup that holds
    /// an app does not hold it up.
    ///
    /// # Errors
    ///
    /// A 409, `store.batch_running`, naming the apps the batches hold, or `store.stack_running`, naming those whose
    /// stack a deploy or a removal holds.
    pub(crate) fn claim_sync(self: &Arc<Self>) -> Result<SyncClaim, ErrorCode> {
        let mut held = self.held();

        if !held.batches.is_empty() {
            let apps: Vec<String> = held.batches.iter().cloned().collect();

            tracing::warn!(apps = %apps.join(", "), "a sync of the store was refused: compose batches run");

            return Err(ErrorCode::BatchRunning { apps });
        }

        if !held.stacks.is_empty() {
            let apps: Vec<String> = held.stacks.iter().cloned().collect();

            tracing::warn!(apps = %apps.join(", "), "a sync of the store was refused: stacks are deployed or removed");

            return Err(ErrorCode::StackRunning { apps });
        }

        held.is_syncing = true;

        Ok(SyncClaim {
            locks: Arc::clone(self),
        })
    }

    /// `apps` once each, in order.
    fn sorted<'a>(apps: impl IntoIterator<Item = &'a str>) -> Vec<String> {
        let apps: BTreeSet<&str> = apps.into_iter().collect();

        apps.into_iter().map(str::to_owned).collect()
    }

    fn claimed(self: &Arc<Self>, holder: Holder, apps: Vec<String>) -> AppClaim {
        AppClaim {
            locks: Arc::clone(self),
            holder,
            apps,
        }
    }

    /// What is held, whatever a panic left it: each claim and release is written whole.
    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Held {
    /// Whether a command holds `app`.
    fn holds(&self, app: &str) -> bool {
        self.batches.contains(app) || self.changes.contains(app) || self.backups.contains(app)
    }
}

impl Drop for AppClaim {
    fn drop(&mut self) {
        let mut held = self.locks.held();
        let apps = match self.holder {
            Holder::Batch => &mut held.batches,
            Holder::Change => &mut held.changes,
            Holder::Backup => &mut held.backups,
            Holder::Stack => &mut held.stacks,
        };

        for app in &self.apps {
            apps.remove(app);
        }
    }
}

impl Drop for SyncClaim {
    fn drop(&mut self) {
        self.locks.held().is_syncing = false;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use hangar_api::ErrorCode;

    use super::AppLocks;

    fn busy(app: &str) -> ErrorCode {
        ErrorCode::AppBusy {
            app: app.to_owned(),
        }
    }

    #[test]
    fn holds_an_app_for_one_command_at_a_time_and_all_its_apps_or_none() {
        let locks = Arc::new(AppLocks::default());
        let batch = locks
            .claim_batch(["alpha", "beta"])
            .expect("nothing is held");

        assert_eq!(
            locks
                .claim_batch(["gamma", "beta"])
                .expect_err("beta is held"),
            busy("beta")
        );
        assert_eq!(
            locks.claim_change("alpha").expect_err("alpha is held"),
            busy("alpha")
        );
        assert!(
            locks.claim_batch(["gamma"]).is_ok(),
            "the refused claim held nothing"
        );

        drop(batch);

        assert!(locks.claim_batch(["alpha", "beta"]).is_ok(), "released");
    }

    #[test]
    fn runs_no_batch_beside_a_sync_and_no_sync_beside_a_batch() {
        let locks = Arc::new(AppLocks::default());
        let change = locks.claim_change("alpha").expect("nothing is held");
        let sync = locks
            .claim_sync()
            .expect("an install takes its turn with a sync apart");

        assert_eq!(
            locks
                .claim_batch(["gamma", "beta"])
                .expect_err("a sync runs"),
            busy("beta")
        );

        drop((sync, change));

        let batch = locks.claim_batch(["gamma", "beta"]).expect("nothing runs");

        assert_eq!(
            locks.claim_sync().expect_err("a batch runs"),
            ErrorCode::BatchRunning {
                apps: vec!["beta".to_owned(), "gamma".to_owned()]
            }
        );

        drop(batch);

        assert!(locks.claim_sync().is_ok());
    }

    #[test]
    fn holds_the_app_of_a_backup_apart_from_every_other_command_but_a_sync() {
        let locks = Arc::new(AppLocks::default());
        let backup = locks.claim_backup("alpha").expect("nothing is held");

        assert_eq!(
            locks
                .claim_batch(["gamma", "alpha"])
                .expect_err("a backup holds alpha"),
            busy("alpha")
        );
        assert_eq!(
            locks.claim_change("alpha").expect_err("held"),
            busy("alpha")
        );
        assert_eq!(
            locks.claim_backup("alpha").expect_err("held"),
            busy("alpha")
        );

        let sync = locks
            .claim_sync()
            .expect("a sync does not wait for a backup");

        assert!(
            locks.claim_backup("beta").is_ok(),
            "nor a backup for a sync"
        );

        drop((sync, backup));

        let batch = locks.claim_batch(["alpha"]).expect("released");

        assert_eq!(
            locks
                .claim_backup("alpha")
                .expect_err("a batch holds alpha"),
            busy("alpha")
        );

        drop(batch);
    }

    #[test]
    fn holds_for_a_batch_the_apps_nobody_holds_and_names_the_others() {
        let locks = Arc::new(AppLocks::default());
        let backup = locks.claim_backup("beta").expect("nothing is held");
        let change = locks.claim_change("delta").expect("nothing is held");

        assert_eq!(
            locks
                .claim_batch(["gamma", "beta", "alpha"])
                .expect_err("a backup holds beta"),
            busy("beta"),
            "a batch of the page is still refused whole"
        );

        let (batch, held) = locks
            .claim_free(["gamma", "delta", "beta", "alpha"])
            .expect("no sync runs");

        assert_eq!(held, ["beta", "delta"]);
        assert_eq!(
            locks
                .claim_change("gamma")
                .expect_err("the batch holds gamma"),
            busy("gamma")
        );
        assert_eq!(
            locks
                .claim_backup("alpha")
                .expect_err("the batch holds alpha"),
            busy("alpha")
        );

        drop((batch, backup, change));

        let sync = locks.claim_sync().expect("nothing is held");

        assert_eq!(
            locks
                .claim_free(["gamma", "beta"])
                .expect_err("a sync runs"),
            busy("beta")
        );

        drop(sync);

        let (_, held) = locks.claim_free(["gamma", "beta"]).expect("released");

        assert!(held.is_empty());
    }

    #[test]
    fn holds_a_stack_apart_from_its_compose_project_but_not_from_its_uninstall() {
        let locks = Arc::new(AppLocks::default());
        let batch = locks.claim_batch(["alpha"]).expect("nothing is held");
        let deploy = locks
            .claim_stack("alpha")
            .expect("a compose batch runs beside a deploy");

        assert_eq!(
            locks
                .claim_stack("alpha")
                .expect_err("a deploy holds alpha"),
            busy("alpha")
        );

        drop(batch);

        assert_eq!(
            locks
                .claim_change("alpha")
                .expect_err("a deploy holds alpha"),
            busy("alpha")
        );

        drop(deploy);

        let uninstall = locks.claim_change("alpha").expect("released");

        assert_eq!(
            locks
                .claim_stack("alpha")
                .expect_err("an uninstall holds alpha"),
            busy("alpha")
        );

        drop(uninstall);

        let deploy = locks.claim_stack("alpha").expect("released");

        assert_eq!(
            locks.claim_sync().expect_err("a deploy holds alpha"),
            ErrorCode::StackRunning {
                apps: vec!["alpha".to_owned()]
            }
        );

        drop(deploy);

        let _sync = locks.claim_sync().expect("nothing is held");

        assert_eq!(
            locks.claim_stack("beta").expect_err("a sync runs"),
            busy("beta")
        );
    }
}
