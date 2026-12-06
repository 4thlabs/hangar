//! The jobs: what the server runs on its own schedules, as the check of the images for an update, or when a user asks
//! for it again. Each job waits its turn in its queue, which runs one at a time; the server keeps the last 50 runs in
//! memory, for the settings.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ErrorDetail;

/// A job the server runs: its kind, and the params of a kind that takes some, as `{ "kind": "backup", "params": { "app":
/// "alpha" } }`. The whole job tells its runs apart: one run of it waits or runs at a time, and it has one cron.
///
/// ```
/// use hangar_api::Job;
///
/// assert_eq!(
///     serde_json::to_value(Job::Backup { app: "alpha".to_owned() }).expect("JSON"),
///     serde_json::json!({ "kind": "backup", "params": { "app": "alpha" } })
/// );
/// assert_eq!(
///     serde_json::to_value(Job::ImageCheck).expect("JSON"),
///     serde_json::json!({ "kind": "image_check" })
/// );
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", content = "params", rename_all = "snake_case")]
pub enum Job {
    /// Asks the registries what they serve for the images the installed apps run, which tells the apps that have an
    /// update: every four hours, at the 17th minute, and once the server starts.
    ImageCheck,
    /// Checks the images again, then updates each app the registry has moved past, `docker compose up -d --pull
    /// always`, one at a time: every night at 04:47.
    AutoUpdate,
    /// Archives the data folder of an app, as its `backups:` entry in `hangar.yml` says: on its `schedule`, and when
    /// a user asks. It fails after six hours.
    Backup {
        /// The app.
        app: String,
    },
}

/// The queue a job waits its turn in: each runs one job at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JobQueue {
    /// The image check and the update of the apps.
    Default,
    /// The backups of the apps, apart, so that a long one holds up no image check.
    Backups,
}

/// Where a run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    /// It waits its turn in its queue.
    Waiting,
    /// It runs.
    Running,
    /// It ended as it should.
    Completed,
    /// It failed: its error says why.
    Failed,
    /// A user canceled it.
    Canceled,
}

/// A run of a job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct JobRun {
    /// Its id, greater than that of every run before it: the first run's is the time the server started, in
    /// milliseconds since 1970, so that the id of a run of the server before a restart names no run of this one.
    pub id: u64,
    /// The job it runs.
    pub job: Job,
    /// The queue it waits in.
    pub queue: JobQueue,
    /// Where it is.
    pub state: JobState,
    /// When it was asked for, on its schedule or by a user, in RFC 3339.
    pub created_at: String,
    /// When it started, in RFC 3339; `None` while it waits, and for one canceled before.
    pub started_at: Option<String>,
    /// When it ended, in RFC 3339; `None` while it waits or runs.
    pub ended_at: Option<String>,
    /// Why it failed; `None` for one that did not.
    pub error: Option<ErrorDetail>,
    /// What it did, for a job that says so, as the update of the apps; `None` while it waits or runs, for one that
    /// failed, for one canceled before it did anything, as while it waited, and for a job that says nothing. A run
    /// canceled once it did something says what it did before it stopped.
    pub result: Option<JobResult>,
}

/// What a run of a job did: its kind, the job's, and its params, as `{ "kind": "auto_update", "params": { "updated":
/// ["gamma"], "failed": [], "skipped": ["alpha"] } }`.
///
/// ```
/// use hangar_api::JobResult;
///
/// assert_eq!(
///     serde_json::to_value(JobResult::AutoUpdate {
///         updated: vec!["gamma".to_owned()],
///         failed: Vec::new(),
///         skipped: vec!["alpha".to_owned()],
///     })
///     .expect("JSON"),
///     serde_json::json!({
///         "kind": "auto_update",
///         "params": { "updated": ["gamma"], "failed": [], "skipped": ["alpha"] },
///     })
/// );
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", content = "params", rename_all = "snake_case")]
pub enum JobResult {
    /// The update of the apps: the apps the registry has moved past, by what it did with them, in the order of
    /// `hangar.yml`. A run that completed lists each of them once; one canceled leaves out the apps it had not
    /// reached.
    AutoUpdate {
        /// The apps it updated.
        updated: Vec<String>,
        /// The apps it failed to update.
        failed: Vec<String>,
        /// The apps another command held, a backup, a batch, an install or an uninstall: a later run updates them.
        skipped: Vec<String>,
    },
}

quoll::group! {
    /// The jobs of the server, run on their schedules or when asked: the last 50 runs, kept in memory.
    #[auth(crate::Session | Bearer)]
    pub group Jobs {
        /// The runs kept, the newest first: those that wait or run, and the last that ended, 50 in all.
        GET "/jobs" => list() -> Vec<JobRun>;

        /// Runs the job of the run `id` again, in a new run that waits its turn in its queue: the run of that job that
        /// waits or runs already, when there is one. A 404 for a run that is not kept.
        POST "/jobs/{id}/run" => run(id: u64) -> JobRun;

        /// Cancels the run `id`: one that waits leaves its queue, one that runs stops at its next step, the end of the
        /// app it updates for the update of the apps. A 404 for a run that is not kept, a 409 for one that ended.
        POST "/jobs/{id}/cancel" => cancel(id: u64) -> JobRun;
    }
}
