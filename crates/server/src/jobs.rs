//! The jobs: what the server runs on its own crons, the image check, the update of the apps and the backup of each app
//! `hangar.yml` gives a schedule, and again when a user asks. They wait their turn in a queue that runs one at a time,
//! the backups in their own, and the server keeps their last 50 runs in memory, for the settings; what the last image
//! check found is kept by the Docker state, for the Docker pages.

mod clock;
mod routes;
mod scheduler;
mod updates;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use hangar_api::{ErrorCode, Job, JobResult};
use hangar_core::{CancellationToken, Config, CronSchedule};
use tokio::sync::watch;

pub(crate) use clock::Clock;
use scheduler::{JobRunner, Scheduler};
pub(crate) use updates::Updates;

use crate::backups::Backups;
use crate::store_files::FRESH_FOR;

/// The jobs of the server, on their crons: the scheduler, running the jobs of the updates and the backups.
pub(crate) type Jobs = Scheduler<HangarJobs>;

/// What runs the server's jobs.
#[derive(Debug)]
pub(crate) struct HangarJobs {
    updates: Updates,
    backups: Arc<Backups>,
}

impl HangarJobs {
    /// Every four hours, off the hour, as the Waku version: each check counts against Docker Hub's limit for an
    /// address, and on the hour is when every other cron asks the registries too.
    const IMAGE_CHECK: &str = "17 */4 * * *";

    /// Every night, when nobody uses the apps, as each update recreates containers, clear of the check at 04:17.
    const AUTO_UPDATE: &str = "47 4 * * *";

    /// The jobs of the server, run by `updates` and `backups`, their crons read in the time of `clock`.
    pub(crate) fn scheduler(updates: Updates, backups: Arc<Backups>, clock: Clock) -> Arc<Jobs> {
        Scheduler::new(Self { updates, backups }, clock)
    }

    /// Starts the crons of `jobs`, and an image check at once, without waiting for the first cron: the registries'
    /// answers are kept in memory alone. The crons of the backups are those of `hangar.yml`, as
    /// [`follow_backups`](Self::follow_backups) reads it.
    pub(crate) fn start(
        jobs: &Arc<Jobs>,
        backups: Arc<Backups>,
        config_changes: watch::Receiver<()>,
    ) {
        for (job, cron) in [
            (Job::ImageCheck, Self::IMAGE_CHECK),
            (Job::AutoUpdate, Self::AUTO_UPDATE),
        ] {
            jobs.schedule(
                job,
                CronSchedule::parse(cron).expect("the crons of the jobs are valid"),
            );
        }

        jobs.enqueue(Job::ImageCheck);

        tokio::spawn(Self::follow_backups(
            Arc::clone(jobs),
            backups,
            config_changes,
            FRESH_FOR,
        ));
    }

    /// Gives `jobs` the crons of the backups of `hangar.yml`, read from the disk by `backups` at once, then each time
    /// `config_changes` tells it changed, and at the latest `every`, once the store is cloned: on a mount that sends no
    /// event, a schedule edited by hand starts within as long as a value is kept. A read that gives the same crons
    /// leaves them as they are. Ends once `config_changes` has no sender.
    async fn follow_backups<R: JobRunner>(
        jobs: Arc<Scheduler<R>>,
        backups: Arc<Backups>,
        mut config_changes: watch::Receiver<()>,
        every: Duration,
    ) {
        loop {
            config_changes.mark_unchanged();

            Self::read_backups(&jobs, &backups).await;

            tokio::select! {
                changed = config_changes.changed() => {
                    if changed.is_err() {
                        return;
                    }
                }
                () = tokio::time::sleep(every) => {}
            }
        }
    }

    /// Gives `jobs` the crons of the backups of `hangar.yml` as it is on the disk now. Before the clone there is no
    /// file, whose read would say so each time: no cron is read. Once cloned, a file not there, as in the middle of a
    /// pull, which removes it before it writes it back, or one that cannot be read leaves the crons as they were.
    async fn read_backups<R: JobRunner>(jobs: &Arc<Scheduler<R>>, backups: &Backups) {
        if !backups.is_store_installed().await {
            return;
        }

        match backups.written_config().await {
            Ok(Some(config)) => Self::schedule_backups(jobs, &config),
            Ok(None) => {
                tracing::debug!("no hangar.yml now: the crons of the backups stay as they were")
            }
            // Logged with its cause: the crons stay as they were.
            Err(code) => tracing::warn!(
                code = code.code(),
                "the crons of the backups are not read again"
            ),
        }
    }

    /// Gives `jobs` a cron for the backup of each app `config` gives a schedule, in place of the one before, and stops
    /// those of the apps it no longer does.
    fn schedule_backups<R: JobRunner>(jobs: &Arc<Scheduler<R>>, config: &Config) {
        let mut scheduled = HashSet::new();

        for backup in &config.backups {
            let Some(schedule) = &backup.schedule else {
                continue;
            };
            let job = Job::Backup {
                app: backup.app.clone(),
            };

            match CronSchedule::parse(schedule) {
                Ok(cron) => {
                    jobs.schedule(job.clone(), cron);
                    scheduled.insert(job);
                }
                // hangar.yml checks its crons as node-cron reads them, which the schedule reads too.
                Err(error) => {
                    tracing::warn!(app = %backup.app, %error, "a backup's cron is not read");
                }
            }
        }

        for job in jobs.scheduled() {
            let is_dropped = match &job {
                Job::Backup { .. } => !scheduled.contains(&job),
                Job::ImageCheck | Job::AutoUpdate => false,
            };

            if is_dropped {
                jobs.unschedule(&job);
            }
        }
    }
}

impl JobRunner for HangarJobs {
    async fn run(
        &self,
        job: Job,
        cancel: CancellationToken,
    ) -> Result<Option<JobResult>, ErrorCode> {
        match job {
            Job::ImageCheck => self.updates.check_images(&cancel).await.map(|()| None),
            Job::AutoUpdate => self.updates.update_apps(&cancel).await,
            Job::Backup { app } => self.backups.back_up(&app, &cancel).await.map(|()| None),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Duration;

    use hangar_api::{ErrorCode, Job, JobResult};
    use hangar_core::{CancellationToken, Config, CronSchedule, Runtime, Store};

    use super::{Clock, HangarJobs, JobRunner, Scheduler};
    use crate::Settings;
    use crate::backups::Backups;
    use crate::notifications::Notifier;
    use crate::store_files::StoreFiles;
    use crate::store_files::tests::seen;
    use tokio::sync::watch;

    /// A runner whose jobs end at once.
    struct Idle;

    impl JobRunner for Idle {
        async fn run(&self, _: Job, _: CancellationToken) -> Result<Option<JobResult>, ErrorCode> {
            Ok(None)
        }
    }

    #[test]
    fn has_valid_crons() {
        for cron in [HangarJobs::IMAGE_CHECK, HangarJobs::AUTO_UPDATE] {
            assert!(CronSchedule::parse(cron).is_ok(), "{cron}");
        }
    }

    /// A scheduler of idle jobs, on a clock that starts on 2026-11-26 at 09:30 UTC.
    fn scheduler() -> Arc<Scheduler<Idle>> {
        let origin = "2026-11-26T09:30:00Z"
            .parse::<jiff::Timestamp>()
            .expect("a time")
            .to_zoned(jiff::tz::TimeZone::UTC);

        Scheduler::new(Idle, Clock::starting_at(origin))
    }

    /// The backups of the data directory at `data`, its files not watched, as on a mount that sends no event, and the
    /// changes they tell, which are none.
    async fn unwatched_backups(data: &Path) -> (Arc<Backups>, watch::Receiver<()>) {
        let data = data.to_str().expect("UTF-8").to_owned();
        let settings = Settings::read(|name| match name {
            "HANGAR_DATA_DIR" => Some(data.clone()),
            "HANGAR_STORE_URL" => Some("https://example.com/store.git".to_owned()),
            "DOMAIN" => Some("example.com".to_owned()),
            "HANGAR_URL" => Some("https://hangar.example.com".to_owned()),
            "HANGAR_SECRET" => Some("0123456789abcdef0123456789abcdef".to_owned()),
            _ => None,
        })
        .expect("the settings are valid");
        let runtime = Runtime::new();
        let files = StoreFiles::unwatched(Store::new(
            settings.store_url.clone(),
            settings.data_dir.clone(),
            runtime.clone(),
        ));
        let changes = files.changes();
        let notifier = Notifier::load(&settings.data_dir).await;
        let backups = Backups::new(&settings, files, runtime, Arc::default(), notifier);

        (Arc::new(backups), changes)
    }

    #[tokio::test(start_paused = true)]
    async fn schedules_the_backups_hangar_yml_gives_a_schedule_and_drops_those_it_no_longer_does() {
        let jobs = scheduler();
        let backup = |app: &str| Job::Backup {
            app: app.to_owned(),
        };
        let scheduled =
            |jobs: &Scheduler<Idle>| jobs.scheduled().into_iter().collect::<HashSet<_>>();
        let config = |source: &str| Config::parse(source).expect("a valid hangar.yml");

        jobs.schedule(
            Job::ImageCheck,
            CronSchedule::parse(HangarJobs::IMAGE_CHECK).expect("a valid cron"),
        );
        HangarJobs::schedule_backups(
            &jobs,
            &config(
                "categories: []\nbackups:\n  - { app: alpha, schedule: '0 3 * * *' }\n  - { app: beta }\n",
            ),
        );

        assert_eq!(
            scheduled(&jobs),
            HashSet::from([Job::ImageCheck, backup("alpha")])
        );

        HangarJobs::schedule_backups(
            &jobs,
            &config("categories: []\nbackups:\n  - { app: beta, schedule: '0 4 * * *' }\n"),
        );

        assert_eq!(
            scheduled(&jobs),
            HashSet::from([Job::ImageCheck, backup("beta")])
        );
    }

    #[tokio::test]
    async fn schedules_a_backup_edited_by_hand_unseen_at_the_latest_after_a_while() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let data = dir.path().join("data");
        let file = data.join("app-store/config/hangar.yml");

        std::fs::create_dir_all(file.parent().expect("a folder")).expect("created");
        std::fs::create_dir_all(data.join("app-store/.git")).expect("created");
        std::fs::write(
            &file,
            "categories: []\nbackups:\n  - { app: beta, schedule: '0 4 * * *' }\n",
        )
        .expect("written");

        let (backups, changes) = unwatched_backups(&data).await;
        let jobs = scheduler();

        tokio::spawn(HangarJobs::follow_backups(
            Arc::clone(&jobs),
            backups,
            changes,
            Duration::from_millis(100),
        ));

        let scheduled = |app: &str| {
            jobs.scheduled().contains(&Job::Backup {
                app: app.to_owned(),
            })
        };

        // Its first read.
        seen("the cron of the backup of beta", || async {
            scheduled("beta")
        })
        .await;

        std::fs::write(
            &file,
            "categories: []\nbackups:\n  - { app: alpha, schedule: '0 3 * * *' }\n",
        )
        .expect("written");

        seen("the cron of a backup edited by hand", || async {
            scheduled("alpha") && !scheduled("beta")
        })
        .await;
    }

    #[tokio::test]
    async fn keeps_the_crons_of_the_backups_while_a_pull_rewrites_hangar_yml() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let data = dir.path().join("data");
        let file = data.join("app-store/config/hangar.yml");
        let source = "categories: []\nbackups:\n  - { app: beta, schedule: '0 4 * * *' }\n";

        std::fs::create_dir_all(file.parent().expect("a folder")).expect("created");
        std::fs::create_dir_all(data.join("app-store/.git")).expect("created");
        std::fs::write(&file, source).expect("written");

        let (backups, _) = unwatched_backups(&data).await;
        let jobs = scheduler();
        let beta = Job::Backup {
            app: "beta".to_owned(),
        };

        HangarJobs::read_backups(&jobs, &backups).await;

        assert_eq!(jobs.scheduled(), std::slice::from_ref(&beta));

        // A pull removes the file before it writes it back: what reads it in between, at an event, is no file that
        // declares none.
        std::fs::remove_file(&file).expect("removed");
        HangarJobs::read_backups(&jobs, &backups).await;

        assert_eq!(
            jobs.scheduled(),
            std::slice::from_ref(&beta),
            "the cron is kept"
        );
        assert_eq!(
            backups.declared("beta").await.map(|_| ()),
            Err(ErrorCode::ConfigUnreadable),
            "a run backs up nothing, and says why"
        );

        std::fs::write(&file, source).expect("written");
        HangarJobs::read_backups(&jobs, &backups).await;

        assert_eq!(jobs.scheduled(), [beta], "the cron is still there");
        assert!(backups.declared("beta").await.is_ok());
    }
}
