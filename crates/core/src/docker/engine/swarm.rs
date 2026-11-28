//! The fields of the swarm's answers Hangar reads, and the bodies of the calls that change it.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use super::null_as_default;

/// What `GET /info` says of this node's place in a swarm.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct SwarmInfo {
    /// `inactive`, `pending`, `active`, `error` or `locked`; empty on a daemon that never was in one.
    pub(crate) local_node_state: String,
    /// Whether this node is a manager that reaches the others: only one can describe the cluster.
    pub(crate) control_available: bool,
    #[serde(rename = "NodeID")]
    pub(crate) node_id: String,
    /// The address this node is reached at, with no port.
    pub(crate) node_addr: String,
    /// Why the node is in the `error` state, as the daemon says it.
    pub(crate) error: String,
    /// The managers this node knows, with their `host:port`.
    #[serde(deserialize_with = "null_as_default")]
    pub(crate) remote_managers: Vec<ManagerPeer>,
    /// Missing on a worker, which does not know the cluster.
    pub(crate) cluster: Option<ClusterInfo>,
}

/// A manager as `GET /info` lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct ManagerPeer {
    #[serde(rename = "NodeID")]
    pub(crate) node_id: String,
    /// Its `host:port`, the port the other nodes join on.
    pub(crate) addr: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub(crate) struct ClusterInfo {
    #[serde(rename = "ID")]
    pub(crate) id: String,
}

/// What `GET /swarm` says of the cluster: its spec, at its version, and the tokens to join it.
#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct SwarmInspection {
    pub(crate) version: ObjectVersion,
    /// Sent back whole by an update, which replaces it.
    pub(crate) spec: serde_json::Value,
    pub(crate) join_tokens: JoinTokens,
}

/// The tokens are secrets: they are left out.
impl fmt::Debug for SwarmInspection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SwarmInspection")
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

/// The tokens a node joins the swarm with, one per role: secrets.
#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct JoinTokens {
    pub(crate) worker: String,
    pub(crate) manager: String,
}

/// The version an object of the swarm is at, which an update of it names, so that two updates never cross.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct ObjectVersion {
    pub(crate) index: u64,
}

/// The body of `POST /swarm/init`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct SwarmInit {
    pub(crate) listen_addr: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) advertise_addr: Option<String>,
}

/// The body of `POST /swarm/join`.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct SwarmJoin {
    pub(crate) listen_addr: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) advertise_addr: Option<String>,
    pub(crate) remote_addrs: Vec<String>,
    /// A secret: left out of its `Debug`.
    pub(crate) join_token: String,
}

impl fmt::Debug for SwarmJoin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SwarmJoin")
            .field("listen_addr", &self.listen_addr)
            .field("advertise_addr", &self.advertise_addr)
            .field("remote_addrs", &self.remote_addrs)
            .finish_non_exhaustive()
    }
}

/// The query of `GET /services/{id}/logs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ServiceLogs {
    pub(crate) follow: bool,
    pub(crate) stdout: bool,
    pub(crate) stderr: bool,
    /// The time the daemon read each line, before it.
    pub(crate) timestamps: bool,
    /// The context of each line, before it and after its time: its task, its node and its service.
    pub(crate) details: bool,
    /// How many lines of the past it starts with.
    pub(crate) tail: &'static str,
}

/// A node as `GET /nodes` lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct NodeInfo {
    #[serde(rename = "ID")]
    pub(crate) id: String,
    pub(crate) version: ObjectVersion,
    pub(crate) spec: NodeSpec,
    pub(crate) description: NodeDescription,
    pub(crate) status: NodeStatusInfo,
    /// Set for a member of the managers' Raft group alone: missing on a worker, and on a node promoted that never
    /// joined it.
    pub(crate) manager_status: Option<ManagerStatus>,
}

/// What can be changed of a node: an update sends it back whole, its fields Hangar does not read included.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct NodeSpec {
    /// `manager` or `worker`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) role: Option<String>,
    /// `active`, `pause` or `drain`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) availability: Option<String>,
    /// Its node labels, which placement constraints read as `node.labels.<key>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) labels: Option<BTreeMap<String, String>>,
    /// The fields Hangar does not read, as `Name`, sent back as they came.
    #[serde(flatten)]
    pub(crate) other: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct NodeDescription {
    pub(crate) hostname: String,
    pub(crate) resources: NodeResources,
    pub(crate) engine: NodeEngine,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct NodeResources {
    #[serde(rename = "NanoCPUs")]
    pub(crate) nano_cpus: u64,
    pub(crate) memory_bytes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct NodeEngine {
    pub(crate) engine_version: String,
    /// The labels its daemon sets from `daemon.json`, read as `engine.labels.<key>`.
    #[serde(deserialize_with = "null_as_default")]
    pub(crate) labels: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct NodeStatusInfo {
    /// `unknown`, `down`, `ready` or `disconnected`.
    pub(crate) state: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct ManagerStatus {
    pub(crate) leader: bool,
}

/// A service as `GET /services?status=true` lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct ServiceInfo {
    #[serde(rename = "ID")]
    pub(crate) id: String,
    pub(crate) spec: ServiceSpec,
    /// Its counts of tasks, which cover a `global` service too, whose desired count follows the eligible nodes.
    pub(crate) service_status: Option<ServiceStatus>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct ServiceSpec {
    /// `<stack>_<service>` for a service of a stack.
    pub(crate) name: String,
    /// `com.docker.stack.namespace` among them, for a service of a stack.
    #[serde(deserialize_with = "null_as_default")]
    pub(crate) labels: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct ServiceStatus {
    pub(crate) running_tasks: u64,
    pub(crate) desired_tasks: u64,
}

/// A task as `GET /tasks` lists it, current or past.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct TaskInfo {
    #[serde(rename = "ID")]
    pub(crate) id: String,
    #[serde(rename = "ServiceID")]
    pub(crate) service_id: String,
    /// Missing while it is not assigned to a node.
    #[serde(rename = "NodeID")]
    pub(crate) node_id: Option<String>,
    /// Missing for a task of a `global` service, which runs one per node.
    pub(crate) slot: Option<u64>,
    pub(crate) desired_state: String,
    pub(crate) status: TaskStatus,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct TaskStatus {
    /// `running`, `failed`, `shutdown`...
    pub(crate) state: String,
    /// When it reached `state`, in RFC 3339.
    pub(crate) timestamp: String,
    /// Why it failed, as the daemon puts it.
    pub(crate) err: String,
}
