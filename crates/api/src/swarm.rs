//! The swarm: the cluster as the server's node sees it, its nodes and their changes, creating or joining a swarm, the
//! join tokens, and the stacks, their tasks, the logs of their services, their deploy, streamed as it runs, and their
//! removal.

use std::collections::BTreeMap;
use std::fmt;

use quoll::Events;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{ErrorDetail, LogEvent, LogRead, Versioned};

/// The swarm as the server's node sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "state",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum SwarmView {
    /// The node is in no swarm: one can be created, or joined.
    Inactive,
    /// The node is joining a swarm.
    Pending,
    /// The node is a manager of a locked swarm, which waits for its unlock key.
    Locked,
    /// The node failed to join a swarm or to stay in one.
    Error {
        /// Why, in the daemon's words, as it reports the node's state.
        reason: String,
    },
    /// The node is a worker, or a manager that lost the others: it knows the managers' addresses, and nothing of the
    /// cluster.
    Worker {
        /// The managers it knows, as `host:port`.
        managers: Vec<String>,
    },
    /// The node is a manager: the whole cluster.
    Manager(SwarmCluster),
}

/// The whole cluster, as only a manager describes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SwarmCluster {
    /// Its id.
    pub id: String,
    /// The id of the node the server runs on.
    pub current_node_id: String,
    /// How many managers the Raft group has.
    pub managers: u64,
    /// How many of them can fail before the cluster loses its quorum.
    pub fault_tolerance: u64,
    /// The server's node first, then the other managers, then the workers, each by hostname.
    pub nodes: Vec<SwarmNode>,
    /// Every stack, and every service outside one, and every installed app that can run in the swarm and runs in no
    /// stack yet, by name.
    pub stacks: Vec<SwarmStack>,
}

/// A node's part in the cluster.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NodeRole {
    /// The manager the others follow.
    Leader,
    /// A manager that follows the leader.
    Manager,
    /// A node that runs tasks.
    Worker,
}

/// Whether the managers hear from a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NodeStatus {
    /// It answers.
    Ready,
    /// It stopped answering.
    Down,
    /// The managers do not know yet.
    Unknown,
    /// It left the swarm's network.
    Disconnected,
}

/// Whether the scheduler places tasks on a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NodeAvailability {
    /// It takes tasks.
    Active,
    /// It keeps its tasks and takes no new ones.
    Pause,
    /// Its tasks move to the other nodes.
    Drain,
}

/// What the server can change on a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NodeAction {
    /// Makes a worker a manager.
    Promote,
    /// Makes a manager a worker.
    Demote,
    /// Moves its tasks to the other nodes, and places no new one on it.
    Drain,
    /// Lets the scheduler place tasks on it again.
    Activate,
    /// Takes a worker that is down out of the swarm.
    Remove,
}

/// One member of the cluster.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SwarmNode {
    /// Its id.
    pub id: String,
    /// Its hostname.
    pub hostname: String,
    /// Its part in the cluster.
    pub role: NodeRole,
    /// Whether the managers hear from it.
    pub status: NodeStatus,
    /// Whether it takes tasks.
    pub availability: NodeAvailability,
    /// Whether it sits in the managers' Raft group: a node promoted that never joined it is a manager in name only.
    pub is_raft_member: bool,
    /// Its CPUs.
    pub cpus: f64,
    /// Its memory, in bytes.
    pub memory_bytes: u64,
    /// The version of its daemon.
    pub engine_version: String,
    /// Its node labels, which placement constraints read as `node.labels.<key>`: the server can change them.
    pub labels: BTreeMap<String, String>,
    /// The labels its daemon sets from `daemon.json`, read as `engine.labels.<key>`: only the host changes them.
    pub engine_labels: BTreeMap<String, String>,
    /// The tasks running on it, every stack counted.
    pub tasks: u64,
    /// The actions that apply to it now, in the order the page offers them.
    pub actions: Vec<NodeAction>,
}

/// How much of a stack runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StackHealth {
    /// Every task it should run.
    Running,
    /// Some of them.
    Partial,
    /// None.
    Stopped,
    /// None, as no stack of it was deployed: an installed app that can run in the swarm.
    Undeployed,
}

/// The tasks of a stack running on a node.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct StackPlacement {
    /// The node's id.
    pub node_id: String,
    /// Its hostname.
    pub hostname: String,
    /// How many of the stack's tasks run on it.
    pub tasks: u64,
}

/// A stack, a service outside one, or an installed app that can run in the swarm.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct SwarmStack {
    /// Its name: the stack's, the service's, or the app's id.
    pub name: String,
    /// How much of it runs.
    pub health: StackHealth,
    /// Its running tasks, every service counted.
    pub running: u64,
    /// The tasks it should run.
    pub desired: u64,
    /// The nodes its tasks run on, in the order of the cluster's nodes; none when it runs nowhere.
    pub placement: Vec<StackPlacement>,
    /// Whether the server can deploy it and remove it: it is named after an installed app with a `compose.swarm.yml`,
    /// whoever deployed it.
    pub manageable: bool,
}

/// A task of a stack, current or past.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct StackTask {
    /// Its id.
    pub id: String,
    /// `<service>.<slot>`, or `<service>.<node id>` for a task of a `global` service.
    pub name: String,
    /// The service it runs, `<stack>_<service>`.
    pub service: String,
    /// The hostname of the node it was placed on; empty while it is not assigned.
    pub node: String,
    /// The state the managers want it in, as `running` or `shutdown`.
    pub desired_state: String,
    /// The state it is in, as `running`, `failed` or `rejected`.
    pub state: String,
    /// When it reached its state, in RFC 3339.
    pub since: String,
    /// Why it failed, in the daemon's words; empty otherwise.
    pub error: String,
}

/// A swarm to create, with this node its first manager.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SwarmInit {
    /// The address the other nodes reach this one at, as `192.168.1.10` or `eth0`; `None` lets the daemon pick it, as
    /// it does on a host with a single address.
    pub advertise_address: Option<String>,
}

/// A swarm to join. Its `Debug` leaves the token out, which is a secret.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SwarmJoin {
    /// A manager's `host:port`, usually on port 2377.
    pub manager_address: String,
    /// The worker or the manager token, `SWMTKN-1-…`, which decides the role this node joins as.
    pub token: String,
    /// The address the other nodes reach this one at; `None` lets the daemon pick it.
    pub advertise_address: Option<String>,
}

impl fmt::Debug for SwarmJoin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SwarmJoin")
            .field("manager_address", &self.manager_address)
            .field("advertise_address", &self.advertise_address)
            .finish_non_exhaustive()
    }
}

/// The role a node joins as, which its token decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JoinRole {
    /// A node that runs tasks.
    Worker,
    /// A node that also takes part in the managers' decisions.
    Manager,
}

/// The commands that add a node to the swarm, one per role, pointing at the server's node. Secrets: they carry the
/// tokens, and their `Debug` leaves them out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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

/// A change of a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct NodeChange {
    /// What to change.
    pub action: NodeAction,
}

/// The node labels to change; the others are left as the daemon has them, so that a label added from the CLI since
/// the page read the node survives.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeLabelChanges {
    /// The labels to add or overwrite, by key: a key a constraint can name, letters, digits, `-`, `_` and `.`, from a
    /// letter or a digit, up to 128; a value of one line, up to 255 characters, empty allowed.
    #[serde(default)]
    pub set: BTreeMap<String, String>,
    /// The keys to drop; a key also in `set` is kept, with its new value.
    #[serde(default)]
    pub remove: Vec<String>,
}

/// An event of a stack's deploy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum StackDeployEvent {
    /// The first event: the command line, its files by their names alone.
    Started {
        /// As `docker stack deploy -c compose.yml -c compose.swarm.yml --detach=false miniflux`.
        command_line: String,
    },
    /// A line `docker stack deploy` printed, stdout and stderr together, without its line break, the values of
    /// `.env.global` and of the server's environment, and the credentials of a URL, taken out. A line the same as the
    /// one before it is left out: without a terminal, docker prints each refresh of its progress anew.
    Line {
        /// The line.
        line: String,
    },
    /// The last event, once the swarm was read again and the end notified.
    End {
        /// Why it failed, as a code and its params beside its English message; `None` when it succeeded.
        error: Option<ErrorDetail>,
    },
}

quoll::group! {
    /// The swarm of the server's node. A change answers once it is done, and the page reads the swarm again.
    #[auth(crate::Session | Bearer)]
    pub group Swarm {
        /// The swarm as the server's node sees it, read from the server's cache, which the daemon's events and time
        /// keep fresh: no event tells of a task. A 503 when the daemon does not answer, or a 409 when it refuses the
        /// lists, as a manager that lost its quorum. Its version is the swarm's, which covers the stacks it marks
        /// manageable, from the store's apps.
        GET "/docker/swarm" => view() -> Versioned<SwarmView>;

        /// Creates a swarm, this node its first manager, listening on every interface on port 2377. A 400 for an
        /// address that is not one, a 409 when the daemon refuses, as when it cannot choose an address on its own.
        POST "/docker/swarm/init" => init(request: &SwarmInit);

        /// Joins a swarm, as a worker or a manager depending on the token, which is never logged. A 400 for an
        /// address or a token that is not one, a 409 when the daemon refuses, as for a manager it cannot reach.
        POST "/docker/swarm/join" => join(request: &SwarmJoin);

        /// The commands that add a node, read anew each time: they carry the tokens. A 409 on a node that is not a
        /// manager.
        GET "/docker/swarm/join-commands" => join_commands() -> JoinCommands;

        /// Replaces the join token of a role, so that the old one stops working; the nodes in the swarm stay.
        POST "/docker/swarm/join-tokens/{role}/rotate" => rotate_token(role: JoinRole);

        /// Changes a node, once the action applies to it as the daemon lists it now: a 404 for a node the swarm does
        /// not have, a 409 when the action does not apply, or when the daemon refuses it.
        POST "/docker/swarm/nodes/{node}" => change_node(node: &str, change: &NodeChange);

        /// Changes a node's labels, over those it has now. A 400 for a label that is not one, a 404 for a node the
        /// swarm does not have.
        PATCH "/docker/swarm/nodes/{node}/labels" => change_labels(node: &str, changes: &NodeLabelChanges);

        /// Every task of a stack, or of a service outside one, current and past, by name then the newest first; none
        /// for a stack that does not run.
        GET "/docker/swarm/stacks/{stack}/tasks" => tasks(stack: &str) -> Vec<StackTask>;

        /// The log of a service of a stack, by its full name, `<stack>_<service>`, followed: every task on every node,
        /// the last `tail` lines of each task, 200 when none, then each new one, each line labelled with its task and
        /// node, as `2026-11-28T10:00:00.000000000Z miniflux_db.1@nas | ready`, and an `end` once the service is gone.
        /// A 400 for a `tail` that is not from 1 to 200, a 404 for a service the stack does not have.
        GET "/docker/swarm/stacks/{stack}/services/{service}/logs"
            => service_logs(stack: &str, service: &str, query read: &LogRead) -> Events<LogEvent>;

        /// Deploys an installed app's stack, its `compose.yml` and its `compose.swarm.yml`, or updates it, and waits for
        /// its replicas: its output as it comes, and an `end`. A 404 for an app that is not installed with a
        /// `compose.swarm.yml`, a 409 while another command holds its stack. The deploy goes on once the stream is
        /// closed, and its end is notified.
        POST "/docker/swarm/stacks/{stack}/deploy" => deploy(stack: &str) -> Events<StackDeployEvent>;

        /// Removes an installed app's stack; the app stays installed, its compose project untouched. A 404 for an app
        /// that is not installed with a `compose.swarm.yml`, a 409 while another command holds its stack.
        DELETE "/docker/swarm/stacks/{stack}" => remove(stack: &str);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_the_view_by_the_node_s_state() {
        assert_eq!(
            serde_json::to_value(SwarmView::Inactive).expect("JSON"),
            serde_json::json!({ "state": "inactive" })
        );
        assert_eq!(
            serde_json::to_value(SwarmView::Worker {
                managers: vec!["10.0.0.1:2377".to_owned()]
            })
            .expect("JSON"),
            serde_json::json!({ "state": "worker", "managers": ["10.0.0.1:2377"] })
        );
    }

    #[test]
    fn leaves_the_tokens_out_of_what_is_logged() {
        let join = SwarmJoin {
            manager_address: "10.0.0.1:2377".to_owned(),
            token: "SWMTKN-1-secret".to_owned(),
            advertise_address: None,
        };
        let commands = JoinCommands {
            worker: "docker swarm join --token SWMTKN-1-secret 10.0.0.1:2377".to_owned(),
            manager: "docker swarm join --token SWMTKN-1-other 10.0.0.1:2377".to_owned(),
        };

        assert!(!format!("{join:?}{commands:?}").contains("SWMTKN"));
    }
}
