//! The swarm's stacks: the `docker stack` commands Hangar runs on the installed apps that ship a `compose.swarm.yml`,
//! on one app or on a group of them.
//!
//! The calls are the Waku version's. An app's stack is named after its id, and its files are its `compose.yml` and its
//! `compose.swarm.yml`, merged in that order. `docker stack` has no `--env-file`: the variables of `.env.global` go
//! into the child's environment, which it interpolates from:
//!
//! ```text
//! docker stack deploy -c <data>/app-installed/<app>/compose.yml -c <data>/app-installed/<app>/compose.swarm.yml \
//!     --detach=false <app>
//! ```
//!
//! ```no_run
//! # async fn example() -> Result<(), hangar_core::StackError> {
//! use hangar_core::{DataDir, Output, Runtime, StackCommand, Stacks};
//!
//! let stacks = Stacks::new(DataDir::from_env().expect("a data directory"), Runtime::new());
//!
//! if stacks.is_manageable("miniflux").await {
//!     stacks.run("miniflux", &StackCommand::Deploy(Vec::new()), Output::Inherit).await?;
//! }
//! # Ok(())
//! # }
//! ```

mod command;
mod error;

use std::collections::BTreeMap;
use std::path::PathBuf;

use futures::future::join_all;

pub use command::StackCommand;
pub use error::StackError;

use crate::store::{AppId, Disk};
use crate::{Command, CommandRunner, DataDir, GlobalEnv, Output, StoreApp};
use command::Order;

/// The `docker stack` commands of a data directory's installed apps that can run in the swarm, run by a
/// [`CommandRunner`].
///
/// Each call checks the app anew, so that an app installed, uninstalled or given a `compose.swarm.yml` meanwhile, by
/// another process or the Waku version, is seen.
#[derive(Debug, Clone)]
pub struct Stacks<R> {
    data_dir: DataDir,
    env: GlobalEnv,
    runner: R,
}

impl<R: CommandRunner> Stacks<R> {
    /// The stacks of `data_dir`'s apps, their commands run by `runner`.
    pub fn new(data_dir: DataDir, runner: R) -> Self {
        Self {
            env: GlobalEnv::new(&data_dir),
            data_dir,
            runner,
        }
    }

    /// Whether Hangar can deploy the stack `app` and remove it: it is named after an installed app that ships a
    /// `compose.swarm.yml` with content, whoever deployed it. A blank one is how an app is taken off the swarm.
    pub async fn is_manageable(&self, app: &str) -> bool {
        self.swarm_file(app).await.is_some()
    }

    /// The apps of `apps` that [`is_manageable`](Self::is_manageable) accepts, in their order, each once: what a
    /// group of apps covers in the swarm, as `store up` covers the apps of its categories.
    pub async fn manageable(&self, apps: &[impl AsRef<str>]) -> Vec<String> {
        let mut manageable: Vec<String> = Vec::new();

        for app in apps.iter().map(AsRef::as_ref) {
            if !manageable.iter().any(|kept| kept == app) && self.is_manageable(app).await {
                manageable.push(app.to_owned());
            }
        }

        manageable
    }

    /// Runs `command` on the stack of `app`, its output going where `output` says, and waits for its end. A
    /// `deploy` first seeds the variables the app references in `.env.global`, which it creates when it is not there,
    /// as an install does: a `compose.swarm.yml` added since may reference variables the install did not seed.
    ///
    /// # Errors
    ///
    /// Returns [`StackError::NotSwarmApp`] when `app` is not installed with a `compose.swarm.yml` that has content,
    /// [`StackError::Env`] when `.env.global` cannot be read, or seeded for a deploy, and [`StackError::Failed`] when
    /// docker fails.
    pub async fn run(
        &self,
        app: &str,
        command: &StackCommand,
        output: Output,
    ) -> Result<(), StackError> {
        let Some(swarm_file) = self.swarm_file(app).await else {
            return Err(StackError::NotSwarmApp {
                app: app.to_owned(),
            });
        };
        let compose_file = self.installed(app).join(StoreApp::COMPOSE_FILE);
        let variables = self.variables(app, command).await?;
        let run = Command::new("docker")
            .args(command.docker_args(app, Self::arg(&compose_file), Self::arg(&swarm_file)))
            .envs(&variables);

        self.runner
            .run(&run, output)
            .await
            .map_err(|source| StackError::Failed {
                app: app.to_owned(),
                command: Box::new(command.clone()),
                source,
            })
    }

    /// Runs `command` on the stacks of `apps`, each checked as [`run`](Self::run) checks it, its output going where
    /// `output` says: a `deploy` one at a time in their order, so that a reverse proxy listed first comes up first, an
    /// `rm` one at a time in reverse, any other on all of them at once. One at a time, it stops at the first failure.
    ///
    /// # Errors
    ///
    /// The first error of [`run`](Self::run), in the order the apps run; at once, the first in the order of `apps`,
    /// once all of them ended.
    pub async fn run_each(
        &self,
        apps: &[impl AsRef<str>],
        command: &StackCommand,
        output: Output,
    ) -> Result<(), StackError> {
        let apps: Vec<&str> = apps.iter().map(AsRef::as_ref).collect();

        match command.order() {
            Order::Forward => self.run_in_turn(apps, command, output).await,
            Order::Reverse => {
                self.run_in_turn(apps.into_iter().rev().collect(), command, output)
                    .await
            }
            Order::Parallel => {
                // Every run goes to its end: a dropped run stops its child, mid-output.
                let runs = apps
                    .into_iter()
                    .map(|app| self.run(app, command, output.clone()));

                join_all(runs).await.into_iter().collect()
            }
        }
    }

    /// Runs `command` on each of `apps`, one at a time, until one fails.
    async fn run_in_turn(
        &self,
        apps: Vec<&str>,
        command: &StackCommand,
        output: Output,
    ) -> Result<(), StackError> {
        for app in apps {
            self.run(app, command, output.clone()).await?;
        }

        Ok(())
    }

    /// The variables of `.env.global` that `command` runs with on `app`: seeded first for a `deploy`.
    async fn variables(
        &self,
        app: &str,
        command: &StackCommand,
    ) -> Result<BTreeMap<String, String>, StackError> {
        let variables = match command {
            StackCommand::Deploy(_) => self.env.ensure_app(app).await,
            StackCommand::Config(_)
            | StackCommand::Rm(_)
            | StackCommand::Ps(_)
            | StackCommand::Services(_)
            | StackCommand::Logs { .. } => self.env.read().await,
        };

        variables.map_err(|source| StackError::Env {
            source: Box::new(source),
        })
    }

    /// The `compose.swarm.yml` of the installed app `app`, when it has content; none for a name that is no app's id.
    async fn swarm_file(&self, app: &str) -> Option<PathBuf> {
        if !AppId::regex().is_match(app) {
            return None;
        }

        let file = self.installed(app).join(StoreApp::SWARM_FILE);

        Disk::has_content(&file).await.then_some(file)
    }

    /// The folder of the installed app `app`, an app's id.
    fn installed(&self, app: &str) -> PathBuf {
        self.data_dir.installed().join(app)
    }

    /// A path of the data directory as an argument: [`DataDir`] made sure it is UTF-8, and an app's id is ASCII.
    fn arg(path: &std::path::Path) -> &str {
        path.to_str()
            .expect("the paths of the data directory are UTF-8")
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;
    use crate::RunError;
    use crate::runtime::fake::{FakeRunner, Reply};

    /// A data directory where `miniflux` is installed with a `compose.swarm.yml`, `blank` with an empty one, and
    /// `glance` with none, each a link to its folder in the store as an install makes it.
    fn data_dir() -> (TempDir, DataDir) {
        let folder = TempDir::new().expect("a temporary directory");
        let data_dir = DataDir::new(folder.path()).expect("a data directory");

        fs::create_dir_all(data_dir.installed()).expect("app-installed/");

        for (app, swarm) in [
            ("miniflux", Some("services: {}\n")),
            ("blank", Some(" \n")),
            ("glance", None),
        ] {
            let store = data_dir.store_apps().join(app);

            fs::create_dir_all(&store).expect("the app's folder");
            fs::write(
                store.join("compose.yml"),
                "services:\n  web:\n    image: ${MINIFLUX_IMAGE}\n",
            )
            .expect("its compose.yml");

            if let Some(swarm) = swarm {
                fs::write(store.join("compose.swarm.yml"), swarm).expect("its compose.swarm.yml");
            }

            std::os::unix::fs::symlink(&store, data_dir.installed().join(app)).expect("its link");
        }

        fs::write(data_dir.env_file(), "DOMAIN=example.com\n").expect(".env.global");

        (folder, data_dir)
    }

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[tokio::test]
    async fn manages_an_installed_app_with_a_compose_swarm_yml_that_has_content() {
        let (_folder, data_dir) = data_dir();
        let stacks = Stacks::new(data_dir, FakeRunner::new());

        assert!(stacks.is_manageable("miniflux").await);

        for app in ["blank", "glance", "absent", "../store/miniflux", ""] {
            assert!(!stacks.is_manageable(app).await, "{app}");
        }

        assert_eq!(
            stacks
                .manageable(&["glance", "miniflux", "blank", "miniflux"])
                .await,
            ["miniflux"]
        );
    }

    #[tokio::test]
    async fn deploys_the_two_files_with_env_global_in_the_environment_once_seeded() {
        let (_folder, data_dir) = data_dir();
        let runner = FakeRunner::new();
        let stacks = Stacks::new(data_dir.clone(), &runner);

        stacks
            .run(
                "miniflux",
                &StackCommand::Deploy(words("--prune")),
                Output::Inherit,
            )
            .await
            .expect("the deploy");

        let installed = data_dir.installed().join("miniflux");
        let [deploy] = runner.runs().try_into().expect("one run");

        assert_eq!(deploy.program, "docker");
        assert_eq!(
            deploy.args,
            [
                "stack".to_owned(),
                "deploy".to_owned(),
                "-c".to_owned(),
                installed.join("compose.yml").display().to_string(),
                "-c".to_owned(),
                installed.join("compose.swarm.yml").display().to_string(),
                "--detach=false".to_owned(),
                "--prune".to_owned(),
                "miniflux".to_owned(),
            ]
        );
        assert_eq!(deploy.env["DOMAIN"], "example.com");
        assert_eq!(
            deploy.env.get("MINIFLUX_IMAGE").map(String::as_str),
            Some(""),
            "seeded first: {:?}",
            deploy.env
        );
        assert!(
            fs::read_to_string(data_dir.env_file())
                .expect(".env.global")
                .contains("MINIFLUX_IMAGE=")
        );
    }

    #[tokio::test]
    async fn refuses_an_app_that_cannot_run_in_the_swarm_before_running_anything() {
        let (_folder, data_dir) = data_dir();
        let runner = FakeRunner::new();
        let stacks = Stacks::new(data_dir, &runner);

        let refused = stacks
            .run("glance", &StackCommand::Rm(Vec::new()), Output::Inherit)
            .await;

        assert!(
            matches!(&refused, Err(StackError::NotSwarmApp { app }) if app == "glance"),
            "{refused:?}"
        );
        assert!(runner.runs().is_empty());
    }

    #[tokio::test]
    async fn removes_the_stacks_of_a_group_in_reverse_and_stops_at_the_first_failure() {
        let (_folder, data_dir) = data_dir();
        let runner = FakeRunner::new();

        fs::write(
            data_dir
                .store_apps()
                .join("glance")
                .join("compose.swarm.yml"),
            "services: {}\n",
        )
        .expect("a compose.swarm.yml");
        runner.reply(Reply::Failure {
            code: 1,
            stderr: "nothing found in stack: miniflux".to_owned(),
        });

        let stacks = Stacks::new(data_dir, &runner);
        let failed = stacks
            .run_each(
                &["glance", "miniflux"],
                &StackCommand::Rm(Vec::new()),
                Output::Inherit,
            )
            .await;

        let Err(StackError::Failed { app, source, .. }) = failed else {
            panic!("a failure: {failed:?}");
        };

        assert_eq!(app, "miniflux");
        assert!(matches!(source, RunError::Failed { code: 1, .. }));
        assert_eq!(
            runner
                .runs()
                .iter()
                .map(|run| run.args.join(" "))
                .collect::<Vec<_>>(),
            ["stack rm miniflux"]
        );
    }

    /// A runner whose run on `miniflux` ends only once the run on `glance` has failed, and records that it ended.
    #[derive(Debug, Default)]
    struct GatedRunner {
        failed: tokio::sync::Notify,
        ended: std::sync::Mutex<Vec<String>>,
    }

    impl CommandRunner for GatedRunner {
        async fn run(&self, command: &Command, _output: Output) -> Result<(), RunError> {
            if command.args.iter().any(|arg| arg == "glance") {
                self.failed.notify_one();

                return Err(RunError::Failed {
                    program: command.program.clone(),
                    code: 1,
                    stderr: "nothing found in stack: glance".to_owned(),
                });
            }

            self.failed.notified().await;
            self.ended
                .lock()
                .expect("no test panics with the lock")
                .push(command.args.join(" "));

            Ok(())
        }

        async fn capture(&self, _command: &Command) -> Result<String, RunError> {
            Ok(String::new())
        }
    }

    #[tokio::test]
    async fn runs_a_read_on_every_app_to_its_end_and_gives_the_first_failure_in_their_order() {
        let (_folder, data_dir) = data_dir();
        let runner = GatedRunner::default();

        fs::write(
            data_dir
                .store_apps()
                .join("glance")
                .join("compose.swarm.yml"),
            "services: {}\n",
        )
        .expect("a compose.swarm.yml");

        let stacks = Stacks::new(data_dir, &runner);
        let failed = stacks
            .run_each(
                &["miniflux", "glance"],
                &StackCommand::Ps(Vec::new()),
                Output::Inherit,
            )
            .await;

        assert!(
            matches!(&failed, Err(StackError::Failed { app, .. }) if app == "glance"),
            "{failed:?}"
        );
        assert_eq!(
            *runner.ended.lock().expect("no test panics with the lock"),
            ["stack ps miniflux"]
        );
    }

    #[tokio::test]
    async fn follows_the_logs_of_a_service_of_the_stack() {
        let (_folder, data_dir) = data_dir();
        let runner = FakeRunner::new();
        let stacks = Stacks::new(data_dir, &runner);
        let logs = StackCommand::parse(words("logs miniflux -f --tail 10")).expect("a command");

        stacks
            .run("miniflux", &logs, Output::Inherit)
            .await
            .expect("the logs");

        assert_eq!(
            runner.runs()[0].args.join(" "),
            "service logs -f --tail 10 miniflux_miniflux"
        );
    }
}
