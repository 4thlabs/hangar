//! Creating a swarm, joining one, and the tokens other nodes join it with.

use std::fmt;

use futures::try_join;

use super::super::Docker;
use super::super::engine::{Swarm as _, SwarmInit, SwarmJoin, Usage as _};
use super::{SwarmError, rejected};

/// The port managers listen on for the other nodes, as `docker swarm init` and `join` default it.
const MANAGER_PORT: u16 = 2377;

/// The address this node listens on for the other nodes: every interface, on the managers' port.
const LISTEN_ADDRESS: &str = "0.0.0.0:2377";

/// What it takes to join an existing swarm. Its `Debug` leaves the token out, which is a secret.
#[derive(Clone, PartialEq, Eq)]
pub struct JoinRequest {
    /// A manager's `host:port`, usually on port 2377.
    pub manager_address: String,
    /// The worker or the manager token, which decides the role this node joins as.
    pub token: String,
    /// The address the other nodes reach this one at; the daemon picks one when the host has a single choice.
    pub advertise_address: Option<String>,
}

impl fmt::Debug for JoinRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JoinRequest")
            .field("manager_address", &self.manager_address)
            .field("advertise_address", &self.advertise_address)
            .finish_non_exhaustive()
    }
}

/// The role a node joins a swarm as, which its token decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JoinRole {
    /// A node that runs tasks.
    Worker,
    /// A node that also takes part in the managers' decisions.
    Manager,
}

/// The commands that add a node to the swarm, one per role it joins as, pointing at this manager. Secrets: they carry
/// the tokens, and their `Debug` leaves them out.
#[derive(Clone, PartialEq, Eq)]
pub struct JoinCommands {
    /// `docker swarm join --token <worker token> <address>`.
    pub worker: String,
    /// `docker swarm join --token <manager token> <address>`.
    pub manager: String,
}

impl fmt::Debug for JoinCommands {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JoinCommands").finish_non_exhaustive()
    }
}

impl Docker {
    /// Makes this node the first manager of a new swarm, listening on every interface on port 2377. The other nodes
    /// reach it at `advertise_address`, which the daemon picks on its own when the host has a single address.
    ///
    /// # Errors
    ///
    /// [`SwarmError::Rejected`] when the daemon refuses, as when it cannot choose an address on its own or is in a
    /// swarm already, and [`SwarmError::Docker`] when it cannot be reached.
    pub async fn init_swarm(&self, advertise_address: Option<&str>) -> Result<(), SwarmError> {
        let request = SwarmInit {
            listen_addr: LISTEN_ADDRESS.to_owned(),
            advertise_addr: advertise_address.map(str::to_owned),
        };

        tracing::info!(advertise_address = ?advertise_address, "creating a swarm");

        self.engine
            .swarm()
            .init(&request)
            .await
            .map_err(|error| rejected("create a swarm", error))
    }

    /// Joins an existing swarm, as a worker or a manager depending on the token, listening on every interface on port
    /// 2377. The token is never logged.
    ///
    /// # Errors
    ///
    /// [`SwarmError::Rejected`] when the daemon refuses, as for a manager it cannot reach or a token that was rotated,
    /// and [`SwarmError::Docker`] when it cannot be reached.
    pub async fn join_swarm(&self, request: &JoinRequest) -> Result<(), SwarmError> {
        let join = SwarmJoin {
            listen_addr: LISTEN_ADDRESS.to_owned(),
            advertise_addr: request.advertise_address.clone(),
            remote_addrs: vec![request.manager_address.clone()],
            join_token: request.token.clone(),
        };

        tracing::info!(manager = %request.manager_address, "joining a swarm");

        self.engine
            .swarm()
            .join(&join)
            .await
            .map_err(|error| rejected("join a swarm", error))
    }

    /// The `docker swarm join` commands of a new node, pointing at this manager: at its address among the managers it
    /// knows, else at its own address on port 2377. Read anew each time: they carry the tokens.
    ///
    /// # Errors
    ///
    /// [`SwarmError::Rejected`] when the daemon refuses, as on a node that is not a manager, and
    /// [`SwarmError::Docker`] when it cannot be reached.
    pub async fn join_commands(&self) -> Result<JoinCommands, SwarmError> {
        let (info, swarm) = try_join!(async { self.engine.usage().info().await }, async {
            self.engine.swarm().inspect().await
        },)
        .map_err(|error| rejected("read the join tokens", error))?;
        let node = &info.swarm;
        let address = node
            .remote_managers
            .iter()
            .find(|manager| manager.node_id == node.node_id)
            .map_or_else(
                || format!("{}:{MANAGER_PORT}", node.node_addr),
                |manager| manager.addr.clone(),
            );
        let command = |token: &str| format!("docker swarm join --token {token} {address}");

        Ok(JoinCommands {
            worker: command(&swarm.join_tokens.worker),
            manager: command(&swarm.join_tokens.manager),
        })
    }

    /// Replaces the join token of `role`, so that a leaked one stops working; the nodes in the swarm stay. The swarm's
    /// spec goes back unchanged, at the version it was read at.
    ///
    /// # Errors
    ///
    /// [`SwarmError::Rejected`] when the daemon refuses, as on a node that is not a manager or for a spec that changed
    /// since it was read, and [`SwarmError::Docker`] when it cannot be reached.
    pub async fn rotate_join_token(&self, role: JoinRole) -> Result<(), SwarmError> {
        let action = "rotate a join token";
        let swarm = self
            .engine
            .swarm()
            .inspect()
            .await
            .map_err(|error| rejected(action, error))?;
        let (worker, manager) = match role {
            JoinRole::Worker => (true, false),
            JoinRole::Manager => (false, true),
        };

        tracing::info!(?role, "rotating a join token");

        self.engine
            .swarm()
            .update(swarm.version.index, worker, manager, &swarm.spec)
            .await
            .map_err(|error| rejected(action, error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_the_tokens_out_of_what_is_logged() {
        let request = JoinRequest {
            manager_address: "10.0.0.1:2377".to_owned(),
            token: "SWMTKN-1-secret".to_owned(),
            advertise_address: None,
        };
        let commands = JoinCommands {
            worker: "docker swarm join --token SWMTKN-1-secret 10.0.0.1:2377".to_owned(),
            manager: "docker swarm join --token SWMTKN-1-other 10.0.0.1:2377".to_owned(),
        };
        let join = SwarmJoin {
            listen_addr: LISTEN_ADDRESS.to_owned(),
            advertise_addr: None,
            remote_addrs: vec![request.manager_address.clone()],
            join_token: request.token.clone(),
        };

        for logged in [
            format!("{request:?}"),
            format!("{commands:?}"),
            format!("{join:?}"),
        ] {
            assert!(!logged.contains("SWMTKN"), "{logged}");
        }

        assert!(format!("{request:?}").contains("10.0.0.1:2377"));
    }
}
