//! Hangar's update of itself: the container it runs in, pulled and recreated by compose from a relay container.
//!
//! Compose cannot run from inside Hangar for this: recreating the container stops it, and the command with it, before
//! the new one is started. A relay container runs the commands instead, from the image Hangar runs, which carries the
//! Docker CLI and compose. It outlives the container it replaces, and stays after it ends, so that
//! `docker logs hangar-self-update` tells why an update did not go through.

use std::fmt;
use std::path::Path;

use jiff::Timestamp;

use super::container::{PROJECT_LABEL, SERVICE_LABEL};
use super::engine::{
    ContainerCreate, ContainerInspection, Containers as _, CreateHealthcheck, CreateHostConfig,
};
use super::{Docker, DockerError};

/// The relay's name: one at a time, and easy to find for `docker logs`.
const SELF_UPDATE_RELAY: &str = "hangar-self-update";

/// The label compose sets to the folder of the project, a path on the host.
const WORKING_DIR_LABEL: &str = "com.docker.compose.project.working_dir";

/// The label compose sets to the project's compose files, paths on the host joined by `,`.
const CONFIG_FILES_LABEL: &str = "com.docker.compose.project.config_files";

/// Where the daemon's socket is in a container, as in Hangar's and in the relay.
const SOCKET_PATH: &str = "/var/run/docker.sock";

/// What the relay runs: a pull first, so that a failed pull leaves Hangar running as it was, then `--no-deps`, which
/// recreates Hangar alone, never the other services of its project. The project's arguments come as positional
/// parameters, so that the shell parses no path and no name.
///
/// Compose runs under `env -i`, with `PATH` and `PWD` alone, as a user runs it by hand from the project's folder: it
/// reads the project's `.env` as it is now, and nothing else. Compose reads the shell's variables over `.env`, so that
/// the image's defaults, as `PUID=1000`, would win over the operator's, and a `DOCKER_HOST` of Hangar's would point the
/// relay at a daemon it may not reach: it uses the socket it mounts. `PWD` is the project's folder, which a `${PWD}` of
/// the file names. `$SERVICE` is expanded by the shell before `env -i` runs. The `.env` beside the compose file must
/// therefore hold every `${...}` the file uses: a value the operator's shell exports, or a systemd `EnvironmentFile`
/// gives, is not seen.
const SCRIPT: &str = concat!(
    r#"env -i PATH="$PATH" PWD="$PWD" docker compose "$@" pull "$SERVICE" && "#,
    r#"env -i PATH="$PATH" PWD="$PWD" docker compose "$@" up -d --no-deps "$SERVICE""#,
);

/// What an update of Hangar pulls and recreates: the compose project and service it runs as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelfUpdateTarget {
    /// The reference Hangar was started from, such as `ghcr.io/4thlabs/hangar:latest`: what the update pulls.
    pub image: String,
    /// The compose project.
    pub project: String,
    /// The compose service.
    pub service: String,
    /// The project's folder, a path on the host, as compose recorded it when it created the container.
    pub working_dir: String,
    /// The project's compose files, paths on the host, as compose recorded them.
    pub config_files: Vec<String>,
}

/// What an update of Hangar would pull and recreate, or why there can be none now; and the last update, as the
/// relay it left tells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelfUpdateStatus {
    /// What an update pulls and recreates, or why Hangar cannot update itself where it runs, or not now.
    pub target: Result<SelfUpdateTarget, SelfUpdateUnavailable>,
    /// The last update, `None` when no relay is left, or when Hangar runs in no container or in one compose did not
    /// create.
    pub run: Option<SelfUpdateRun>,
}

/// The last update of Hangar, as its relay tells it, seen from the server that reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SelfUpdateRun {
    /// How it ended; `None` while its relay runs, or when it never ran.
    pub outcome: Option<SelfUpdateOutcome>,
    /// Whether the server's container was created after the relay started: the update recreated Hangar, and this is
    /// the new server. Both times are the daemon's, so no clock of Hangar's takes part.
    pub created_this_server: bool,
}

/// How an update of Hangar ended, by its relay's exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SelfUpdateOutcome {
    /// The relay exited with 0: the image was pulled, and Hangar recreated if it changed.
    Succeeded,
    /// The relay exited with another code, or the daemon reports it dead: the update failed, and Hangar runs as
    /// before.
    Failed,
}

/// Why Hangar cannot update itself where it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SelfUpdateUnavailable {
    /// Hangar does not run in a container: its hostname names none.
    NoContainer,
    /// Hangar's container was not created by compose: it lacks compose's labels.
    NoCompose,
    /// An update runs already: its relay runs.
    InProgress,
}

impl fmt::Display for SelfUpdateUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoContainer => "Hangar does not run in a Docker container",
            Self::NoCompose => "Hangar was not started with Docker Compose",
            Self::InProgress => "a Hangar update is already running",
        })
    }
}

/// A read or a start of Hangar's update of itself that failed.
#[derive(Debug, thiserror::Error)]
pub enum SelfUpdateError {
    /// Hangar cannot update itself where it runs, or not now.
    #[error("{0}")]
    Unavailable(SelfUpdateUnavailable),

    /// The daemon could not be reached, or answered with an error.
    #[error(transparent)]
    Docker(#[from] DockerError),
}

impl Docker {
    /// What an update of Hangar would pull and recreate, Hangar running in `container`, the hostname Docker gives it,
    /// its short id, `None` when the hostname is unknown, or why there can be none: Hangar runs in no container, in one
    /// compose did not create, or the relay of an update runs. And the last update, read from the relay it left.
    ///
    /// # Errors
    ///
    /// [`DockerError`] when the daemon cannot be reached, or answers with an error.
    pub async fn self_update_status(
        &self,
        container: Option<&str>,
    ) -> Result<SelfUpdateStatus, DockerError> {
        let own = match self.own_container(container).await {
            Ok(own) => own,
            Err(SelfUpdateError::Unavailable(reason)) => {
                return Ok(SelfUpdateStatus {
                    target: Err(reason),
                    run: None,
                });
            }
            Err(SelfUpdateError::Docker(error)) => return Err(error),
        };
        // A Hangar compose did not create cannot update itself: its relay, if any, is not read, so that a daemon that
        // fails to inspect it does not turn the answer into a failure.
        let target = match Self::target_of(&own) {
            Ok(target) => target,
            Err(reason) => {
                return Ok(SelfUpdateStatus {
                    target: Err(reason),
                    run: None,
                });
            }
        };
        let relay = self.relay().await?;
        let target = if relay.as_ref().is_some_and(|relay| relay.state.running) {
            Err(SelfUpdateUnavailable::InProgress)
        } else {
            Ok(target)
        };

        Ok(SelfUpdateStatus {
            target,
            run: relay.as_ref().map(|relay| Self::run_of(relay, &own)),
        })
    }

    /// Starts the relay that updates Hangar, which runs in `container`, and returns as soon as it runs: the update
    /// stops this process soon after. The relay a previous update left is removed first. The relay runs from the image
    /// Hangar runs, by its id: the tag may already name the new image. It mounts the daemon's socket, from where
    /// Hangar's own comes, and the project's folders at their paths on the host, as the daemon resolves the compose
    /// files' relative paths against those, and `${PWD}` from the relay's working directory.
    ///
    /// Two starts at once may both find no relay, or one find the relay the other created and has not started yet, as
    /// one that does not run: the second's create then fails, as the name is taken, or it removes the first's relay,
    /// whose start then fails. A caller serializes its starts, as the server does.
    ///
    /// # Errors
    ///
    /// [`SelfUpdateError::Unavailable`] when Hangar runs in no container, in one compose did not create, or while an
    /// update runs; [`SelfUpdateError::Docker`] when the daemon cannot be reached, or refuses to create or to start the
    /// relay.
    pub async fn start_self_update(
        &self,
        container: Option<&str>,
    ) -> Result<SelfUpdateTarget, SelfUpdateError> {
        let own = self.own_container(container).await?;
        let target = Self::target_of(&own).map_err(SelfUpdateError::Unavailable)?;

        self.remove_finished_relay().await?;

        let socket = own
            .mounts
            .iter()
            .find(|mount| mount.destination == SOCKET_PATH)
            .map_or(SOCKET_PATH, |mount| mount.source.as_str());
        let mut binds = vec![format!("{socket}:{SOCKET_PATH}")];

        for folder in Self::project_folders(&target) {
            binds.push(format!("{folder}:{folder}"));
        }

        let request = ContainerCreate {
            image: own.image.clone(),
            entrypoint: Self::relay_entrypoint(&target),
            cmd: Vec::new(),
            env: vec![format!("SERVICE={}", target.service)],
            working_dir: target.working_dir.clone(),
            // The image's checks Hangar's server, which the relay does not run: it would only fail, every 30 s.
            healthcheck: CreateHealthcheck {
                test: vec!["NONE".to_owned()],
            },
            host_config: CreateHostConfig { binds },
        };
        let created = self
            .engine
            .containers()
            .create(SELF_UPDATE_RELAY, &request)
            .await
            .map_err(|error| DockerError::daemon("create the self-update relay", error))?;

        self.engine
            .containers()
            .start(&created.id)
            .await
            .map_err(|error| DockerError::daemon("start the self-update relay", error))?;

        tracing::info!(image = %target.image, "self-update started");

        Ok(target)
    }

    /// The container Hangar runs in, as the daemon inspects it.
    async fn own_container(
        &self,
        container: Option<&str>,
    ) -> Result<ContainerInspection, SelfUpdateError> {
        let no_container = SelfUpdateError::Unavailable(SelfUpdateUnavailable::NoContainer);
        let Some(container) = container else {
            return Err(no_container);
        };

        match self.engine.containers().inspect(container).await {
            Ok(inspection) => Ok(inspection),
            // Out of a container, the hostname names none. Any other failure is the daemon's.
            Err(error) if DockerError::is_gone(&error) => Err(no_container),
            Err(error) => Err(DockerError::daemon("inspect Hangar's container", error).into()),
        }
    }

    /// The relay a previous update left, if any.
    async fn relay(&self) -> Result<Option<ContainerInspection>, DockerError> {
        match self.engine.containers().inspect(SELF_UPDATE_RELAY).await {
            Ok(relay) => Ok(Some(relay)),
            Err(error) if DockerError::is_gone(&error) => Ok(None),
            Err(error) => Err(DockerError::daemon("inspect the self-update relay", error)),
        }
    }

    /// Clears the relay a previous update left out of the way of its name, unless it still runs, with the anonymous
    /// volume Hangar's image declares for its data, which nothing else removes: one per update would pile up.
    async fn remove_finished_relay(&self) -> Result<(), SelfUpdateError> {
        let Some(relay) = self.relay().await? else {
            return Ok(());
        };

        if relay.state.running {
            return Err(SelfUpdateError::Unavailable(
                SelfUpdateUnavailable::InProgress,
            ));
        }

        match self
            .engine
            .containers()
            .remove(SELF_UPDATE_RELAY, true)
            .await
        {
            Ok(()) => Ok(()),
            // Removed meanwhile: its name is free all the same.
            Err(error) if DockerError::is_gone(&error) => Ok(()),
            Err(error) => Err(DockerError::daemon("remove the self-update relay", error).into()),
        }
    }

    /// The update of `relay`, seen from the server that runs in `own`.
    fn run_of(relay: &ContainerInspection, own: &ContainerInspection) -> SelfUpdateRun {
        SelfUpdateRun {
            outcome: Self::outcome_of(relay),
            created_this_server: Self::created_after_start(own, relay),
        }
    }

    /// How the update of `relay` ended: one that exited tells it by its exit code, and one the daemon could not stop or
    /// remove, `dead`, failed; one that runs, or was only created, has none yet.
    fn outcome_of(relay: &ContainerInspection) -> Option<SelfUpdateOutcome> {
        match relay.state.status.as_str() {
            "exited" if relay.state.exit_code == 0 => Some(SelfUpdateOutcome::Succeeded),
            "exited" | "dead" => Some(SelfUpdateOutcome::Failed),
            _ => None,
        }
    }

    /// Whether `own` was created after `relay` started: compose runs in the relay, so a container created since was
    /// created by that update. A relay only created never started. The times are compared as times: Go writes them
    /// without the trailing zeros of their fraction, so that their text does not sort as they do.
    fn created_after_start(own: &ContainerInspection, relay: &ContainerInspection) -> bool {
        if relay.state.status == "created" {
            return false;
        }

        match (
            own.created.parse::<Timestamp>(),
            relay.state.started_at.parse::<Timestamp>(),
        ) {
            (Ok(created), Ok(started)) => created > started,
            _ => {
                tracing::debug!(
                    created = %own.created,
                    started = %relay.state.started_at,
                    "the daemon's times of Hangar's container and of its update do not read",
                );

                false
            }
        }
    }

    /// Where compose says Hangar's container comes from, which only a container it created carries.
    fn target_of(
        container: &ContainerInspection,
    ) -> Result<SelfUpdateTarget, SelfUpdateUnavailable> {
        let label = |name: &str| {
            container
                .config
                .labels
                .get(name)
                .filter(|value| !value.is_empty())
                .cloned()
        };
        let (Some(project), Some(service), Some(working_dir), Some(config_files)) = (
            label(PROJECT_LABEL),
            label(SERVICE_LABEL),
            label(WORKING_DIR_LABEL),
            label(CONFIG_FILES_LABEL),
        ) else {
            return Err(SelfUpdateUnavailable::NoCompose);
        };

        Ok(SelfUpdateTarget {
            image: container.config.image.clone(),
            project,
            service,
            working_dir,
            config_files: config_files.split(',').map(str::to_owned).collect(),
        })
    }

    /// The relay's entrypoint: the script, then the arguments of the project, `-p`, `--project-directory` and each
    /// `-f`, which the script passes to each compose command.
    fn relay_entrypoint(target: &SelfUpdateTarget) -> Vec<String> {
        let mut entrypoint = vec![
            "sh".to_owned(),
            "-c".to_owned(),
            SCRIPT.to_owned(),
            "sh".to_owned(),
            "-p".to_owned(),
            target.project.clone(),
            "--project-directory".to_owned(),
            target.working_dir.clone(),
        ];

        for file in &target.config_files {
            entrypoint.push("-f".to_owned());
            entrypoint.push(file.clone());
        }

        entrypoint
    }

    /// The project's folder and those of its compose files, each once, in that order.
    fn project_folders(target: &SelfUpdateTarget) -> Vec<&str> {
        let mut folders = vec![target.working_dir.as_str()];
        let parents = target
            .config_files
            .iter()
            .filter_map(|file| Path::new(file).parent()?.to_str());

        for parent in parents {
            if !parent.is_empty() && !folders.contains(&parent) {
                folders.push(parent);
            }
        }

        folders
    }
}
