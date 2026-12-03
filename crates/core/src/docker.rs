//! Docker, through its Engine API: the containers of each compose project, their logs and stats, the images they run,
//! what their registries serve now, the usage of the whole host, the daemon's events, the swarm: its nodes, the tasks
//! of its stacks and the logs of their services, and Hangar's update of itself, through a relay container.
//!
//! [`Docker`] is the client. Each of its reads is fresh, never cached: caching them belongs to the server, which
//! follows [`Docker::events`] to know when a read went stale.
//!
//! ```no_run
//! # async fn example() -> Result<(), hangar_core::DockerError> {
//! use hangar_core::Docker;
//!
//! let docker = Docker::connect()?;
//! let containers = docker.containers().await?;
//!
//! for project in containers.summaries(["jellyfin", "miniflux"]) {
//!     println!("{}: {:?}", project.name, project.status);
//! }
//! # Ok(())
//! # }
//! ```

mod compose;
mod container;
mod engine;
mod error;
mod events;
mod frames;
mod host;
mod images;
mod logs;
mod overview;
mod registry;
mod self_update;
mod stats;
mod swarm;

pub use compose::{
    ComposeContainers, ComposeProjectDetail, ComposeProjectSummary, ComposeService, ProjectStatus,
};
pub use container::{ComposeContainer, ContainerDetails, ContainerState, Health, PublishedPort};
pub use error::{DaemonError, DockerError};
pub use events::DockerChange;
pub use images::{ImageDigests, RunningImage};
pub use overview::{ContainerCounts, DockerOverview, ImageCounts, VolumeCounts};
pub use registry::RegistryDigests;
pub use self_update::{
    SelfUpdateError, SelfUpdateOutcome, SelfUpdateRun, SelfUpdateStatus, SelfUpdateTarget,
    SelfUpdateUnavailable,
};
pub use stats::{ContainerMetrics, StatsFrame};
pub use swarm::{
    JoinCommands, JoinRequest, JoinRole, LabelChanges, NodeAction, NodeAvailability, NodeRefusal,
    NodeRole, NodeState, NodeStatus, StackHealth, StackPlacement, StackPresence, StackTask,
    SwarmCluster, SwarmError, SwarmLocalState, SwarmNode, SwarmStack, SwarmView,
};

use std::time::Duration;

use engine::EngineClient;
use host::{DEADLINE, Host};

/// The most calls of one read in flight at once, one per container: a host with many containers is read in turns
/// rather than in one burst.
const CONCURRENT_CALLS: usize = 16;

/// A client of the Docker daemon that `DOCKER_HOST` names, else of Docker's own socket, `/var/run/docker.sock`.
///
/// It reaches a daemon on a Unix socket, `unix:///path`, or on TCP without TLS, `tcp://host:port`, which serve version
/// 1.44 of the Engine API, Docker 25 and later. Cloning it is cheap, and the clones share their connections.
#[derive(Debug, Clone)]
pub struct Docker {
    engine: EngineClient,
}

impl Docker {
    /// How long a call waits for the head of its answer, per attempt.
    pub const DEADLINE: Duration = DEADLINE;

    /// A client of the daemon that `DOCKER_HOST` names, else of Docker's own socket. It connects at its first call, so
    /// a daemon that does not answer yet is not an error here, nor a host that does not resolve: those fail the
    /// calls. A call that gets no answer within 30 seconds fails too; on a followed log and on the events, the
    /// deadline is for the head of the answer alone. A read is tried again, up to twice, after a failure that may
    /// pass, as a connection that a proxy closed before the answer: the deadline is then per attempt.
    ///
    /// # Errors
    ///
    /// - [`DockerError::UnsupportedHost`] when `DOCKER_HOST` names neither a Unix socket nor a TCP address, or a port
    ///   that is not a number from 1 to 65535;
    /// - [`DockerError::UnsupportedTls`] when `DOCKER_TLS_VERIFY` asks for TLS to a daemon on TCP;
    /// - [`DockerError::Daemon`] when the HTTP client cannot be built, as when the system's TLS settings do not load.
    pub fn connect() -> Result<Self, DockerError> {
        let engine = Host::from_env()?.client()?;

        Ok(Self { engine })
    }

    /// A client of the daemon `docker_host` names, written as `DOCKER_HOST` is, `unix:///path` or `tcp://host:port`,
    /// whatever the environment says: as a test's daemon on port 0. It connects as [`Docker::connect`] does.
    ///
    /// # Errors
    ///
    /// [`DockerError::UnsupportedHost`] when `docker_host` names neither a Unix socket nor a TCP address;
    /// [`DockerError::Daemon`] when the HTTP client cannot be built.
    pub fn with_host(docker_host: &str) -> Result<Self, DockerError> {
        let engine = Host::parse(Some(docker_host))?.client()?;

        Ok(Self { engine })
    }
}
