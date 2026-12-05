//! The swarm, on the core's [`Docker`](hangar_core::Docker) and [`Stacks`]: the cluster as the server's node sees it,
//! read from the Docker cache, its nodes and their changes, creating or joining a swarm, the join tokens, and the
//! stacks of the installed apps, their tasks, the logs of their services, their deploy, which runs on its own whoever
//! reads its output and notifies its end, and their removal, an uninstall's too.

mod deploy;
mod routes;
mod views;

use std::collections::BTreeSet;
use std::sync::{Arc, LazyLock};

use futures::{StreamExt, stream};
use hangar_api::{
    ErrorCode, JoinCommands, LogEvent, NotificationLevel, NotificationMessage, Shown, StackTask,
    SwarmInit, SwarmJoin, Versioned,
};
use hangar_core::{
    Docker, DockerError, JoinRequest, LabelChanges, NodeRefusal, Runtime, Secrets, StackCommand,
    StackError, StackPresence, Stacks, SwarmError,
};
use quoll::{Error, Events, Result};
use regex::Regex;

use crate::Settings;
use crate::app_locks::AppLocks;
use crate::changes::{Joined, NotServed, Served, shown_version, swarm_version};
use crate::docker::{ContainersView, DockerState, LoadFailed};
use crate::failure::Failure;
use crate::notifications::{Notification, Notifier};
use crate::store::CommandLog;
use crate::store_files::{Apps, StoreFiles};
use views::SwarmViews;

/// An address a node is reached at: a host, `host:port`, `[ipv6]:port` or an interface's name, as `eth0`. ASCII, as the
/// Waku version's JavaScript reads `\w`; Unicode's would make the pattern too large to compile.
static ADDRESS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_.:\[\]-]{1,255}$").expect("the pattern is valid"));

/// A join token, as `docker swarm join-token` prints it.
static JOIN_TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^SWMTKN-1-[A-Za-z0-9_-]{1,255}$").expect("the pattern is valid"));

/// What the routes of the swarm run on: the Docker state, whose cache keeps the swarm and whose client changes it,
/// the stacks of the installed apps, the store's files, which say which can run in the swarm, the notifications of a
/// deploy's end, and the apps each command holds. Shared: `App` holds it in an `Arc`.
#[derive(Debug)]
pub(crate) struct SwarmState {
    docker: Arc<DockerState>,
    stacks: Stacks<Runtime>,
    /// The store's files, as the server keeps them.
    files: StoreFiles,
    notifier: Notifier,
    locks: Arc<AppLocks>,
}

/// What a read of [`Shown::Swarm`] is made of: the swarm, and the stacks Hangar manages in it, which the store's apps
/// say on a manager; none on a worker or outside a swarm, whatever the apps. The read and the follow stream both build it
/// with [`of`](Joined::of).
pub(crate) struct SwarmRead {
    swarm: Arc<hangar_core::SwarmView>,
    manageable: BTreeSet<String>,
}

impl SwarmRead {
    /// The read of `swarm` on a node that manages no stack, a worker or one outside a swarm, which takes none of the
    /// store's apps: `None` on a manager.
    fn unmanaged(swarm: &Arc<hangar_core::SwarmView>) -> Option<Self> {
        match &**swarm {
            hangar_core::SwarmView::Manager(_) => None,
            hangar_core::SwarmView::Outside { .. } | hangar_core::SwarmView::Worker { .. } => {
                Some(Self {
                    swarm: Arc::clone(swarm),
                    manageable: BTreeSet::new(),
                })
            }
        }
    }
}

impl Joined for SwarmRead {
    type First = Arc<hangar_core::SwarmView>;
    type Second = Arc<Apps>;

    fn of(
        swarm: &Served<Self::First>,
        apps: &Served<Self::Second>,
    ) -> std::result::Result<Self, NotServed> {
        let swarm = swarm
            .as_ref()
            .map_err(|error| NotServed::Swarm(error.clone()))?;

        if let Some(read) = Self::unmanaged(swarm) {
            return Ok(read);
        }

        let apps = apps
            .as_ref()
            .map_err(|error| NotServed::Apps(error.clone()))?;

        Ok(Self {
            swarm: Arc::clone(swarm),
            manageable: apps
                .installed()
                .into_iter()
                .filter(|app| app.swarm_ready)
                .map(|app| app.id)
                .collect(),
        })
    }

    fn version(&self) -> String {
        swarm_version(&self.swarm, &self.manageable)
    }
}

impl SwarmState {
    /// The page a notification of a stack leads to.
    const HREF: &str = "/cluster";

    /// The swarm of the server's settings, its stacks run by `runtime`, read from `docker`, a deploy's end told to
    /// `notifier`, and a deploy or a removal holding its app in `locks`.
    pub(crate) fn new(
        settings: &Settings,
        files: StoreFiles,
        runtime: Runtime,
        docker: Arc<DockerState>,
        notifier: Notifier,
        locks: Arc<AppLocks>,
    ) -> Arc<Self> {
        Arc::new(Self {
            docker,
            stacks: Stacks::new(settings.data_dir.clone(), runtime.clone()),
            files,
            notifier,
            locks,
        })
    }

    /// The swarm as the server's node sees it, its stacks marked manageable when they are installed apps that can run
    /// in it, with the versions of the swarm and of the containers, each built as the follow stream builds it. A manager
    /// waits for the store's apps, and fails when they cannot be read. A worker, or a node outside a swarm, manages no
    /// stack, and waits for the apps a settle's wait at most, for the containers' version alone: it is left out while
    /// the containers or the apps are not served, or not read in time.
    pub(crate) async fn view(&self) -> Result<Versioned<hangar_api::SwarmView>> {
        let swarm = self.docker.swarm().await;
        let unmanaged = swarm
            .as_ref()
            .map(SwarmRead::unmanaged)
            .map_err(|error| NotServed::Swarm(error.clone()).answer())?;
        let read = async {
            match unmanaged {
                Some(read) => Ok((read, self.apps_in_time().await)),
                None => {
                    let apps = self.files.apps().await;

                    SwarmRead::of(&swarm, &apps).map(|read| (read, Some(apps)))
                }
            }
        };
        let (read, containers) = tokio::join!(read, self.docker.containers());
        let (read, apps) = read.map_err(|failed| failed.answer())?;
        let mut versions = vec![shown_version(Shown::Swarm, read.version())];

        if let Some(Ok(containers)) = apps.map(|apps| ContainersView::of(&containers, &apps)) {
            versions.push(shown_version(Shown::Containers, containers.version()));
        }

        Ok(Versioned {
            value: SwarmViews::view(&read.swarm, &read.manageable),
            versions,
        })
    }

    /// The store's apps as a read is served them, within a settle's wait: `None` when they are not read in time, as
    /// before their first load on a slow disk. For a read that takes them for a version alone, which they must not hold.
    async fn apps_in_time(&self) -> Option<Served<Arc<Apps>>> {
        let apps = tokio::time::timeout(DockerState::SETTLE, self.files.apps())
            .await
            .ok();

        if apps.is_none() {
            tracing::debug!(
                value = "the store's apps",
                wait = ?DockerState::SETTLE,
                "the store's apps were not read in time: the swarm's read lists no version of the containers"
            );
        }

        apps
    }

    /// Creates a swarm, once its address is checked, then reads it again.
    async fn init(&self, request: SwarmInit) -> Result<()> {
        let address = Self::address(request.advertise_address.as_deref())?;

        self.docker
            .docker()
            .init_swarm(address.as_deref())
            .await
            .map_err(|error| Self::refused(&error, &Secrets::default()))?;
        self.docker.settle_swarm().await;

        Ok(())
    }

    /// Joins a swarm, once its addresses and its token are checked, then reads it again. The token is never logged,
    /// and taken out of what the daemon says.
    async fn join(&self, request: SwarmJoin) -> Result<()> {
        let manager_address = request.manager_address.trim();
        let token = request.token.trim();

        if !ADDRESS.is_match(manager_address) {
            return Err(Self::invalid_address(manager_address));
        }

        if !JOIN_TOKEN.is_match(token) {
            tracing::warn!("a join of a swarm was refused: its token is not one");

            return Err(ErrorCode::InvalidToken.into());
        }

        let join = JoinRequest {
            manager_address: manager_address.to_owned(),
            token: token.to_owned(),
            advertise_address: Self::address(request.advertise_address.as_deref())?,
        };

        self.docker
            .docker()
            .join_swarm(&join)
            .await
            .map_err(|error| Self::refused(&error, &Secrets::new([token])))?;
        self.docker.settle_swarm().await;

        Ok(())
    }

    /// The join commands, never kept.
    async fn join_commands(&self) -> Result<JoinCommands> {
        let commands = self
            .docker
            .docker()
            .join_commands()
            .await
            .map_err(|error| Self::refused(&error, &Secrets::default()))?;

        Ok(JoinCommands {
            worker: commands.worker,
            manager: commands.manager,
        })
    }

    /// Replaces a join token.
    async fn rotate_token(&self, role: hangar_api::JoinRole) -> Result<()> {
        self.docker
            .docker()
            .rotate_join_token(SwarmViews::core_role(role))
            .await
            .map_err(|error| Self::refused(&error, &Secrets::default()))
    }

    /// Changes a node, then reads the swarm again.
    async fn change_node(&self, node: &str, action: hangar_api::NodeAction) -> Result<()> {
        self.docker
            .docker()
            .change_node(node, SwarmViews::core_action(action))
            .await
            .map_err(|error| Self::refused(&error, &Secrets::default()))?;
        self.docker.settle_swarm().await;

        Ok(())
    }

    /// Changes a node's labels, then reads the swarm again.
    async fn change_labels(&self, node: &str, changes: hangar_api::NodeLabelChanges) -> Result<()> {
        let changes = LabelChanges {
            set: changes.set,
            remove: changes.remove.into_iter().collect(),
        };

        self.docker
            .docker()
            .change_node_labels(node, &changes)
            .await
            .map_err(|error| Self::refused(&error, &Secrets::default()))?;
        self.docker.settle_swarm().await;

        Ok(())
    }

    /// The tasks of a stack.
    async fn tasks(&self, stack: &str) -> Result<Vec<StackTask>> {
        let tasks = self
            .docker
            .docker()
            .stack_tasks(stack)
            .await
            .map_err(|error| Self::refused(&error, &Secrets::default()))?;

        Ok(tasks.into_iter().map(SwarmViews::task).collect())
    }

    /// The followed log of a service of a stack, ended by [`LogEvent::End`], or by a problem when the daemon fails.
    async fn service_logs(&self, stack: &str, service: &str) -> Result<Events<LogEvent>> {
        let lines = self
            .docker
            .docker()
            .service_logs(stack, service)
            .await
            .map_err(|error| Self::refused(&error, &Secrets::default()))?;
        let events = lines
            .map(|line| {
                line.map(|line| LogEvent::Line { line })
                    .map_err(|error| Failure::logged(ErrorCode::DockerUnavailable, &error))
            })
            .chain(stream::once(async { Ok(LogEvent::End) }));

        Ok(Events::try_new(events))
    }

    /// Removes the stack of an installed app that can run in the swarm, holding it meanwhile, then reads the swarm
    /// again.
    async fn remove(&self, stack: &str) -> Result<()> {
        self.require_manageable(stack).await?;

        let _claim = self.locks.claim_stack(stack)?;
        let removed = self
            .stacks
            .run(
                stack,
                &StackCommand::Rm(Vec::new()),
                CommandLog::lines("docker stack rm", stack),
            )
            .await;

        self.docker.settle_swarm().await;

        removed.map_err(|error| Self::stack_failed(stack, &error, Self::remove_failed).into())
    }

    /// Removes the stack of `app`, which an uninstall holds, when this node is a manager and the swarm runs one of it,
    /// as the daemon tells it now: asked of the daemon, not of what is kept, which a stack deployed or removed outside
    /// Hangar may have left behind, and only the services of the stack's label, within the client's deadline whatever
    /// its retries. A daemon that fails, or does not answer in time, or a node in a swarm it cannot read now, joining,
    /// locked or failed in it, leaves the stack unknown: logged, and notified as maybe left when the app could have
    /// one; never decided from a kept view. A failure of the removal
    /// leaves the stack, and is logged and notified too, as the app must still be able to leave Hangar: only a manager
    /// can remove a stack.
    pub(crate) async fn remove_on_uninstall(&self, app: &str) {
        let asked =
            tokio::time::timeout(Docker::DEADLINE, self.docker.docker().stack_presence(app)).await;

        match asked {
            Ok(Ok(StackPresence::Runs)) => {}
            Ok(Ok(StackPresence::Absent)) => return,
            Ok(Ok(StackPresence::Unknown { state, error })) => {
                tracing::warn!(
                    %app,
                    value = "swarm",
                    ?state,
                    %error,
                    "this node is in a swarm it cannot read now, joining, locked or failed in it: any stack an app \
                     uninstalled has may be left in the swarm"
                );

                return self.stack_unknown(app).await;
            }
            Ok(Err(error)) => {
                tracing::warn!(
                    %app,
                    value = "swarm",
                    error = %Failure::chain(&error),
                    "could not tell whether an app uninstalled has a stack: any it has may be left in the swarm"
                );

                return self.stack_unknown(app).await;
            }
            Err(_) => {
                tracing::warn!(
                    %app,
                    value = "swarm",
                    wait = ?Docker::DEADLINE,
                    "the Docker daemon did not tell in time whether an app uninstalled has a stack: any it has may \
                     be left in the swarm"
                );

                return self.stack_unknown(app).await;
            }
        }

        let removed = self
            .stacks
            .run(
                app,
                &StackCommand::Rm(Vec::new()),
                CommandLog::lines("docker stack rm", app),
            )
            .await;

        self.docker.settle_swarm().await;

        if let Err(error) = removed {
            tracing::warn!(
                %app,
                error = %Failure::chain(&error),
                "the stack of an app uninstalled could not be removed: it is left to remove from a manager"
            );
            self.warn_of(NotificationMessage::StackLeftover {
                stack: app.to_owned(),
            });
        }
    }

    /// Notifies that the stack of `app`, uninstalled, which the daemon did not tell of, may be left in the swarm, when
    /// the app could have one: its `compose.swarm.yml`, still in reach. An app that has none was never deployed by
    /// Hangar, and is told of in the log alone.
    async fn stack_unknown(&self, app: &str) {
        if self.stacks.is_manageable(app).await {
            self.warn_of(NotificationMessage::StackMaybeLeft {
                stack: app.to_owned(),
            });
        }
    }

    /// Notifies `message`, a warning about the stack of an app uninstalled, which links to the cluster's page.
    fn warn_of(&self, message: NotificationMessage) {
        self.notifier.notify(Notification {
            level: NotificationLevel::Warning,
            message,
            href: Some(Self::HREF.to_owned()),
            dedupe_key: None,
        });
    }

    /// The 404 of a stack that is not an installed app's with a `compose.swarm.yml`.
    async fn require_manageable(&self, stack: &str) -> Result<()> {
        if self.stacks.is_manageable(stack).await {
            return Ok(());
        }

        tracing::warn!(stack = ?stack, "a stack was refused: not an installed app ready for the swarm");

        Err(ErrorCode::NotSwarmApp {
            stack: stack.to_owned(),
        }
        .into())
    }

    /// The values a deploy's output may echo, which the page must not see: those of `.env.global` and of the server's
    /// environment.
    async fn secrets(&self) -> Secrets {
        // Read from the disk, or the last whole file: a secret added by hand is masked whether or not the watcher saw
        // it, and a file being written masks what it did.
        let variables = self.files.env_now().await.unwrap_or_else(|error| {
            tracing::warn!(
                error = %Failure::chain(&error),
                "could not read .env.global: the output of a deploy is masked of the server's environment alone"
            );

            Arc::default()
        });

        Secrets::with_environment(&variables)
    }

    /// `address`, trimmed, once checked; `None` for none, or a blank one.
    fn address(address: Option<&str>) -> Result<Option<String>> {
        let Some(address) = address.map(str::trim).filter(|address| !address.is_empty()) else {
            return Ok(None);
        };

        if !ADDRESS.is_match(address) {
            return Err(Self::invalid_address(address));
        }

        Ok(Some(address.to_owned()))
    }

    /// The 400 of an address that is none.
    fn invalid_address(address: &str) -> Error {
        tracing::warn!(address = ?address, "a swarm's address was refused");

        ErrorCode::InvalidAddress {
            address: address.to_owned(),
        }
        .into()
    }

    /// The answer of a failed read or change of the swarm: Hangar's refusal, or the daemon's in its own words, `secrets`
    /// taken out, or a daemon out of reach, logged whole.
    fn refused(error: &SwarmError, secrets: &Secrets) -> Error {
        let code = match error {
            SwarmError::Refused { node, refusal, .. } => {
                let node = node.clone();

                match refusal {
                    NodeRefusal::AlreadyDone => ErrorCode::NodeAlreadyDone { node },
                    NodeRefusal::LastManager => ErrorCode::LastManager { node },
                    NodeRefusal::NotRaftMember => ErrorCode::NotRaftMember { node },
                    NodeRefusal::ManagerNotRemovable => ErrorCode::ManagerNotRemovable { node },
                    NodeRefusal::NodeNotDown => ErrorCode::NodeNotDown { node },
                }
            }
            SwarmError::UnknownNode { node } => ErrorCode::UnknownNode { node: node.clone() },
            SwarmError::UnknownService { stack, service } => ErrorCode::UnknownService {
                stack: stack.clone(),
                service: service.clone(),
            },
            SwarmError::InvalidLabelKey { key } => ErrorCode::InvalidLabelKey { key: key.clone() },
            SwarmError::InvalidLabelValue { key } => {
                ErrorCode::InvalidLabelValue { key: key.clone() }
            }
            SwarmError::Rejected {
                action,
                status,
                message,
            } => {
                let message = secrets.mask(&Failure::redacted(message));

                tracing::warn!(action, status, message = %message, "the Docker daemon refused a swarm call");

                ErrorCode::DaemonRefused { message }
            }
            SwarmError::Docker(
                source @ (DockerError::NotFound { .. }
                | DockerError::UnsupportedHost { .. }
                | DockerError::UnsupportedTls
                | DockerError::Daemon { .. }),
            ) => {
                return Failure::logged(ErrorCode::DockerUnavailable, source);
            }
        };

        tracing::warn!(code = code.code(), "a swarm call was refused");

        code.into()
    }

    /// The answer of a read of the swarm from the cache that failed.
    pub(crate) fn load_failed(error: &quoll_cache::Error) -> Error {
        match error.downcast_ref::<LoadFailed<SwarmError>>() {
            Some(failed) => Self::refused(failed.error(), &Secrets::default()),
            None => DockerState::unavailable("swarm", error),
        }
    }

    /// The code of a failed `docker stack` command on `stack`, logged whole: `failed` for docker's own failure.
    fn stack_failed(stack: &str, error: &StackError, failed: fn(&str) -> ErrorCode) -> ErrorCode {
        let code = match error {
            StackError::NotSwarmApp { .. } => ErrorCode::NotSwarmApp {
                stack: stack.to_owned(),
            },
            StackError::Env { .. } => ErrorCode::EnvSaveFailed,
            StackError::NoCommand { .. }
            | StackError::UnknownCommand { .. }
            | StackError::MissingService
            | StackError::Failed { .. } => failed(stack),
        };

        Failure::logged_code(code, error)
    }

    /// The code of a removal that failed.
    fn remove_failed(stack: &str) -> ErrorCode {
        ErrorCode::RemoveFailed {
            stack: stack.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ADDRESS, JOIN_TOKEN};

    #[test]
    fn takes_a_host_a_port_an_ipv6_or_an_interface_as_an_address() {
        for address in [
            "192.168.1.10",
            "nas:2377",
            "[fe80::1]:2377",
            "eth0",
            "nas.lan",
        ] {
            assert!(ADDRESS.is_match(address), "{address}");
        }

        for address in ["", "eth0; rm -rf /", "nas lan", "café", &"a".repeat(256)] {
            assert!(!ADDRESS.is_match(address), "{address}");
        }
    }

    #[test]
    fn takes_a_token_as_docker_prints_it() {
        assert!(JOIN_TOKEN.is_match(
            "SWMTKN-1-3pu6hszjas19xyp7ghgosyx9k8atbfcr8p2is99znpy26u2lkl-1awxwuwd3z9j1z3puu7rcgdbx"
        ));

        for token in [
            "",
            "SWMTKN-1-",
            "SWMTKN-2-abc",
            "SWMTKN-1-abc def",
            "SWMTKN-1-é",
        ] {
            assert!(!JOIN_TOKEN.is_match(token), "{token}");
        }
    }
}
