//! The core of Hangar, on no web framework, so that the `hangar` binary and the server both run on it. It holds its
//! version, the environment both read their variables from, the runtime, which runs `docker`, `docker compose` and
//! `git`, Docker, the store, with its configuration, its users and the global environment, the hashes of their
//! passwords and of their tokens, compose, which brings the installed apps up and down, one or a batch, the stacks,
//! which deploy and remove them in the swarm, the backups of the apps' data, and the secrets a command's output may
//! echo, taken out before it is shown.

#[cfg(unix)]
mod backups;
mod compose;
mod docker;
mod environment;
mod password;
mod runtime;
mod secrets;
mod stack;
mod store;
mod token;
mod version;

#[cfg(unix)]
pub use backups::{AppBackups, ArchiveFile, BackupArchive, BackupError, BackupSummary};
pub use compose::{
    AppOutcome, AppStatus, BatchEvent, BatchReport, Compose, ComposeBatch, ComposeCommand,
    ComposeError, OnFailure, UpOptions,
};
pub use docker::{
    ComposeContainer, ComposeContainers, ComposeProjectDetail, ComposeProjectSummary,
    ComposeService, ContainerCounts, ContainerDetails, ContainerMetrics, ContainerState,
    DaemonError, Docker, DockerChange, DockerError, DockerOverview, Health, ImageCounts,
    ImageDigests, JoinCommands, JoinRequest, JoinRole, LabelChanges, NodeAction, NodeAvailability,
    NodeRefusal, NodeRole, NodeState, NodeStatus, ProjectStatus, PublishedPort, RegistryDigests,
    RunningImage, SelfUpdateError, SelfUpdateOutcome, SelfUpdateRun, SelfUpdateStatus,
    SelfUpdateTarget, SelfUpdateUnavailable, StackHealth, StackPlacement, StackPresence, StackTask,
    StatsFrame, SwarmCluster, SwarmError, SwarmLocalState, SwarmNode, SwarmStack, SwarmView,
    VolumeCounts,
};
pub use environment::{Environment, VariableFileError, VariableValue};
pub use password::{PasswordError, PasswordHash};
pub use runtime::{Command, CommandRunner, Output, RunError, Runtime};
pub use secrets::Secrets;
pub use stack::{StackCommand, StackError, Stacks};
pub use store::{
    AppFiles, Backup, Category, Column, Config, ConfigError, CronError, CronSchedule, DataDir,
    Dotenv, FollowedCard, GlobalEnv, PasswordHashError, PasswordHashes, SavedFile, ServiceOptions,
    Store, StoreApp, StoreError, User, Widget, WidgetKind, YamlError,
};
pub use token::{TokenHash, TokenHashError};
pub use tokio_util::sync::CancellationToken;
pub use version::VERSION;
