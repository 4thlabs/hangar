//! The swarm as this node's daemon sees it: the whole cluster on a manager, the managers' addresses on a worker, or
//! the state of a node in none.

use std::collections::{BTreeMap, HashMap};

use futures::try_join;

use super::super::Docker;
use super::super::engine::{
    NO_FILTER, NodeInfo, Nodes as _, ServiceInfo, Services as _, SwarmInfo, TaskInfo, Tasks as _,
    Usage as _,
};
use super::rules::{NodeAction, NodeRole, NodeState};
use super::{STACK_LABEL, SwarmError, hostname, rejected, stack_name, task_filters};

/// What this node's daemon says of its place in a swarm, outside a working membership.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SwarmLocalState {
    /// It is in no swarm.
    Inactive,
    /// It is joining one.
    Pending,
    /// It is a manager whose swarm is locked: it waits for its unlock key.
    Locked,
    /// It failed to join or to stay in one, or reports a state Hangar does not know.
    Error,
}

/// Whether the swarm runs a stack this node could remove, as [`Docker::stack_presence`] reads it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum StackPresence {
    /// This node is a manager, and the swarm runs the stack.
    Runs,
    /// None this node could remove: the swarm runs no such stack, the node is in no swarm, or it is a worker, as only
    /// a manager can remove a stack.
    Absent,
    /// The node is in a swarm it cannot read now: one it is joining, locked by autolock, or failed in. Whether the
    /// stack runs is not known.
    Unknown {
        /// Which.
        state: SwarmLocalState,
        /// Why it failed, as the daemon says it; empty unless it did.
        error: String,
    },
}

/// The swarm as this node's daemon sees it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SwarmView {
    /// The node is in no working swarm: none at all, or one it is joining, locked or failed in.
    Outside {
        /// Which.
        state: SwarmLocalState,
        /// Why it failed, as the daemon says it; empty unless it did.
        error: String,
    },
    /// The node is a worker, or a manager that lost the others: it knows the managers' addresses, but nothing of the
    /// cluster itself, not even its id.
    Worker {
        /// The managers it knows, as `host:port`.
        managers: Vec<String>,
    },
    /// The node is a manager: the whole cluster.
    Manager(SwarmCluster),
}

/// The whole cluster, as only a manager's daemon can describe it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct SwarmCluster {
    /// Its id.
    pub id: String,
    /// The id of the node Hangar runs on.
    pub current_node_id: String,
    /// How many managers the Raft group has; [`fault_tolerance`](Self::fault_tolerance) turns it into how many may
    /// fail.
    pub managers: usize,
    /// This node first, then the other managers, then the workers, each by hostname.
    pub nodes: Vec<SwarmNode>,
    /// Every stack, and every service outside one, by name, those running nowhere included.
    pub stacks: Vec<SwarmStack>,
}

/// One member of the cluster.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct SwarmNode {
    /// Its id.
    pub id: String,
    /// Its hostname; its id when it reports none.
    pub hostname: String,
    /// Its role, status, availability and membership of the Raft group.
    pub state: NodeState,
    /// Its CPUs, in billionths of one, as the daemon counts them: [`cpus`](Self::cpus) gives them as a number.
    pub nano_cpus: u64,
    /// Its memory, in bytes.
    pub memory_bytes: u64,
    /// The version of its daemon.
    pub engine_version: String,
    /// Its node labels, which placement constraints read as `node.labels.<key>`; Hangar can change them.
    pub labels: BTreeMap<String, String>,
    /// The labels its daemon sets from `daemon.json`, read as `engine.labels.<key>`; only the host changes them.
    pub engine_labels: BTreeMap<String, String>,
    /// The tasks running on it, every stack counted.
    pub tasks: usize,
    /// What Hangar can change on it now, as [`NodeState::actions`] gives them.
    pub actions: Vec<NodeAction>,
}

/// How much of a stack runs across the cluster.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StackHealth {
    /// Every task it should run.
    Running,
    /// Some of them.
    Partial,
    /// None.
    Stopped,
}

/// Where a stack's tasks run: a node, and how many of them.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StackPlacement {
    /// The node's id.
    pub node_id: String,
    /// Its hostname.
    pub hostname: String,
    /// The stack's tasks running on it.
    pub tasks: usize,
}

/// One stack, or one service outside a stack, across the cluster.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct SwarmStack {
    /// Its name: the stack's, or the service's.
    pub name: String,
    /// How much of it runs.
    pub health: StackHealth,
    /// Its running tasks, every service counted, as the daemon counts them.
    pub running: u64,
    /// The tasks it should run; for a `global` service, one per eligible node.
    pub desired: u64,
    /// The nodes a task of it runs on, in the order of [`SwarmCluster::nodes`]; none when it runs nowhere.
    pub placement: Vec<StackPlacement>,
}

impl SwarmLocalState {
    /// The state `GET /info` names; none at all is a daemon that never was in a swarm.
    fn from_daemon(state: &str) -> Self {
        match state {
            "" | "inactive" => Self::Inactive,
            "pending" => Self::Pending,
            "locked" => Self::Locked,
            _ => Self::Error,
        }
    }
}

impl SwarmCluster {
    /// How many managers can fail before the others no longer form a majority, and the cluster loses its quorum.
    ///
    /// ```
    /// use hangar_core::SwarmCluster;
    ///
    /// assert_eq!(SwarmCluster::tolerance(1), 0);
    /// assert_eq!(SwarmCluster::tolerance(3), 1);
    /// assert_eq!(SwarmCluster::tolerance(4), 1);
    /// ```
    pub fn tolerance(managers: usize) -> usize {
        managers.saturating_sub(1) / 2
    }

    /// How many of its managers can fail before it loses its quorum, as [`tolerance`](Self::tolerance) counts it.
    pub fn fault_tolerance(&self) -> usize {
        Self::tolerance(self.managers)
    }

    /// The cluster that the lists of a manager describe; `running` holds the tasks that run, whose services are in
    /// `services`.
    fn new(
        swarm: SwarmInfo,
        nodes: &[NodeInfo],
        services: &[ServiceInfo],
        running: &[TaskInfo],
    ) -> Self {
        let managers = NodeState::managers(nodes);
        let current_node_id = swarm.node_id;
        let mut described: Vec<SwarmNode> = nodes
            .iter()
            .map(|node| SwarmNode::new(node, running, managers))
            .collect();

        described.sort_by(|a, b| {
            let rank = |node: &SwarmNode| match (node.id == current_node_id, node.state.role) {
                (true, _) => 0,
                (false, NodeRole::Leader | NodeRole::Manager) => 1,
                (false, NodeRole::Worker) => 2,
            };

            rank(a)
                .cmp(&rank(b))
                .then_with(|| a.hostname.cmp(&b.hostname))
        });

        let stacks = SwarmStack::all(services, running, &described);

        Self {
            id: swarm.cluster.map(|cluster| cluster.id).unwrap_or_default(),
            current_node_id,
            managers,
            nodes: described,
            stacks,
        }
    }
}

impl SwarmNode {
    /// `node`, with the tasks of `running` on it.
    fn new(node: &NodeInfo, running: &[TaskInfo], managers: usize) -> Self {
        let state = NodeState::of(node);
        let resources = &node.description.resources;

        Self {
            id: node.id.clone(),
            hostname: hostname(node).to_owned(),
            state,
            nano_cpus: resources.nano_cpus,
            memory_bytes: resources.memory_bytes,
            engine_version: node.description.engine.engine_version.clone(),
            labels: node.spec.labels.clone().unwrap_or_default(),
            engine_labels: node.description.engine.labels.clone(),
            tasks: running
                .iter()
                .filter(|task| task.node_id.as_deref() == Some(&node.id))
                .count(),
            actions: state.actions(managers),
        }
    }

    /// Its CPUs, a fraction for a limit below one.
    #[must_use]
    pub fn cpus(&self) -> f64 {
        #[expect(
            clippy::cast_precision_loss,
            reason = "a node's billionths of a CPU are far below 2^52"
        )]
        let cpus = self.nano_cpus as f64 / 1e9;

        cpus
    }
}

impl SwarmStack {
    /// Every stack of `services`, by name, its health from the counts the daemon keeps per service, and the nodes of
    /// `nodes`, already sorted, its tasks of `running` run on.
    fn all(services: &[ServiceInfo], running: &[TaskInfo], nodes: &[SwarmNode]) -> Vec<Self> {
        let mut counts: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
        let stacks: HashMap<&str, &str> = services
            .iter()
            .map(|service| (service.id.as_str(), stack_name(service)))
            .collect();

        for service in services {
            let count = counts.entry(stack_name(service)).or_default();
            let status = service.service_status.clone().unwrap_or_default();

            count.0 += status.running_tasks;
            count.1 += status.desired_tasks;
        }

        counts
            .into_iter()
            .map(|(name, (running_count, desired))| {
                let placement = nodes
                    .iter()
                    .map(|node| StackPlacement {
                        node_id: node.id.clone(),
                        hostname: node.hostname.clone(),
                        tasks: running
                            .iter()
                            .filter(|task| {
                                stacks.get(task.service_id.as_str()) == Some(&name)
                                    && task.node_id.as_deref() == Some(&node.id)
                            })
                            .count(),
                    })
                    .filter(|place| place.tasks > 0)
                    .collect();

                Self {
                    name: name.to_owned(),
                    health: StackHealth::of(running_count, desired),
                    running: running_count,
                    desired,
                    placement,
                }
            })
            .collect()
    }
}

impl StackHealth {
    /// The health of a stack that runs `running` tasks of the `desired` ones.
    fn of(running: u64, desired: u64) -> Self {
        if running == 0 {
            Self::Stopped
        } else if running >= desired {
            Self::Running
        } else {
            Self::Partial
        }
    }
}

impl SwarmView {
    /// The view that `swarm`, from `GET /info`, gives of a node that is not a working manager; `None` for one that
    /// is, whose cluster the caller reads.
    fn outside_or_worker(swarm: &SwarmInfo) -> Option<Self> {
        if swarm.local_node_state != "active" {
            return Some(Self::Outside {
                state: SwarmLocalState::from_daemon(&swarm.local_node_state),
                error: swarm.error.clone(),
            });
        }

        if !swarm.control_available {
            let managers = swarm
                .remote_managers
                .iter()
                .map(|manager| manager.addr.clone())
                .collect();

            return Some(Self::Worker { managers });
        }

        None
    }
}

impl Docker {
    /// Whether this node is a manager of a swarm that runs the stack `stack`, as the daemon tells it now: its info,
    /// then the services that carry the stack's label, and nothing else of the cluster. A node in no swarm, or a
    /// worker, runs none it could remove: only a manager can. A node joining a swarm, locked or failed in one may be a
    /// manager of a swarm that runs it: [`StackPresence::Unknown`].
    ///
    /// # Errors
    ///
    /// [`SwarmError::Rejected`] when the daemon answers an error of its own, as a manager that lost its quorum, with
    /// its status and its message, and [`SwarmError::Docker`] when it cannot be reached.
    pub async fn stack_presence(&self, stack: &str) -> Result<StackPresence, SwarmError> {
        let info = self
            .engine
            .usage()
            .info()
            .await
            .map_err(|error| rejected("read the swarm", error))?;

        match SwarmView::outside_or_worker(&info.swarm) {
            None => {}
            Some(
                SwarmView::Outside {
                    state: SwarmLocalState::Inactive,
                    ..
                }
                | SwarmView::Worker { .. },
            ) => return Ok(StackPresence::Absent),
            Some(SwarmView::Outside { state, error }) => {
                return Ok(StackPresence::Unknown { state, error });
            }
            Some(SwarmView::Manager(_)) => {
                unreachable!("outside_or_worker gives no manager's view")
            }
        }

        let filters =
            serde_json::json!({ "label": [format!("{STACK_LABEL}={stack}")] }).to_string();
        let services = self
            .engine
            .services()
            .list(false, &filters)
            .await
            .map_err(|error| rejected("list the services of a stack", error))?;

        // What the daemon answered is checked against the label, not taken as filtered.
        if services.iter().any(|service| stack_name(service) == stack) {
            Ok(StackPresence::Runs)
        } else {
            Ok(StackPresence::Absent)
        }
    }

    /// The swarm as this node's daemon sees it: on a manager, the whole cluster, its nodes and its stacks; on a
    /// worker, the managers' addresses; outside a swarm, its state. `GET /info` comes first: the cluster-wide calls
    /// answer 503 on a worker, so they are made on a manager alone.
    ///
    /// A task whose service was removed since the list is on its way out: it counts nowhere.
    ///
    /// # Errors
    ///
    /// [`SwarmError::Rejected`] when the daemon answers an error of its own, as a manager that lost its quorum, with
    /// its status and its message, and [`SwarmError::Docker`] when it cannot be reached.
    pub async fn swarm(&self) -> Result<SwarmView, SwarmError> {
        let info = self
            .engine
            .usage()
            .info()
            .await
            .map_err(|error| rejected("read the swarm", error))?;

        if let Some(view) = SwarmView::outside_or_worker(&info.swarm) {
            return Ok(view);
        }

        let running_tasks = task_filters([], Some("running"));
        let (nodes, services, tasks) = try_join!(
            async { self.engine.nodes().list().await },
            async { self.engine.services().list(true, NO_FILTER).await },
            async { self.engine.tasks().list(&running_tasks).await },
        )
        .map_err(|error| rejected("read the swarm's nodes and services", error))?;
        let running: Vec<TaskInfo> = tasks
            .into_iter()
            .filter(|task| {
                task.status.state == "running"
                    && services.iter().any(|service| service.id == task.service_id)
            })
            .collect();

        Ok(SwarmView::Manager(SwarmCluster::new(
            info.swarm, &nodes, &services, &running,
        )))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::rules::{NodeAvailability, NodeStatus};
    use super::*;

    fn read<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> T {
        serde_json::from_value(value).expect("the daemon's JSON")
    }

    #[test]
    fn reads_a_node_in_no_swarm_and_one_that_failed_to_join() {
        let inactive: SwarmInfo = read(json!({ "LocalNodeState": "inactive" }));
        let never: SwarmInfo = read(json!({}));
        let failed: SwarmInfo =
            read(json!({ "LocalNodeState": "error", "Error": "manager unreachable" }));

        assert_eq!(
            SwarmView::outside_or_worker(&inactive),
            Some(SwarmView::Outside {
                state: SwarmLocalState::Inactive,
                error: String::new()
            })
        );
        assert_eq!(
            SwarmView::outside_or_worker(&never),
            SwarmView::outside_or_worker(&inactive)
        );
        assert_eq!(
            SwarmView::outside_or_worker(&failed),
            Some(SwarmView::Outside {
                state: SwarmLocalState::Error,
                error: "manager unreachable".to_owned()
            })
        );
    }

    #[test]
    fn reads_a_worker_as_the_managers_it_knows() {
        let worker: SwarmInfo = read(json!({
            "LocalNodeState": "active",
            "ControlAvailable": false,
            "RemoteManagers": [{ "NodeID": "m1", "Addr": "10.0.0.1:2377" }],
        }));

        assert_eq!(
            SwarmView::outside_or_worker(&worker),
            Some(SwarmView::Worker {
                managers: vec!["10.0.0.1:2377".to_owned()]
            })
        );
    }

    /// A cluster of a leader `nas`, this node, a manager `pi` and two workers, `zeta` drained and `alpha` down, with
    /// a stack `miniflux` of two services and a lone service `whoami` that runs nowhere.
    fn cluster() -> SwarmCluster {
        let swarm: SwarmInfo = read(json!({
            "LocalNodeState": "active",
            "ControlAvailable": true,
            "NodeID": "pi",
            "Cluster": { "ID": "c1" },
        }));
        let nodes: Vec<NodeInfo> = read(json!([
            {
                "ID": "zeta",
                "Spec": { "Role": "worker", "Availability": "drain", "Labels": null },
                "Description": { "Hostname": "zeta", "Resources": { "NanoCPUs": 4_000_000_000_u64, "MemoryBytes": 8 } },
                "Status": { "State": "ready" },
            },
            {
                "ID": "nas",
                "Spec": { "Role": "manager", "Availability": "active", "Labels": { "storage": "ssd" } },
                "Description": {
                    "Hostname": "nas",
                    "Engine": { "EngineVersion": "29.0.0", "Labels": { "gpu": "nvidia" } },
                },
                "Status": { "State": "ready" },
                "ManagerStatus": { "Leader": true },
            },
            {
                "ID": "alpha",
                "Spec": { "Role": "worker", "Availability": "active" },
                "Description": { "Hostname": "alpha" },
                "Status": { "State": "down" },
            },
            {
                "ID": "pi",
                "Spec": { "Role": "manager", "Availability": "active" },
                "Description": { "Hostname": "pi" },
                "Status": { "State": "ready" },
                "ManagerStatus": { "Leader": false },
            },
        ]));
        let services: Vec<ServiceInfo> = read(json!([
            {
                "ID": "s-app",
                "Spec": { "Name": "miniflux_miniflux", "Labels": { "com.docker.stack.namespace": "miniflux" } },
                "ServiceStatus": { "RunningTasks": 1, "DesiredTasks": 2 },
            },
            {
                "ID": "s-db",
                "Spec": { "Name": "miniflux_db", "Labels": { "com.docker.stack.namespace": "miniflux" } },
                "ServiceStatus": { "RunningTasks": 1, "DesiredTasks": 1 },
            },
            {
                "ID": "s-whoami",
                "Spec": { "Name": "whoami" },
                "ServiceStatus": { "RunningTasks": 0, "DesiredTasks": 1 },
            },
        ]));
        let running: Vec<TaskInfo> = read(json!([
            { "ID": "t1", "ServiceID": "s-app", "NodeID": "nas", "Slot": 1, "Status": { "State": "running" } },
            { "ID": "t2", "ServiceID": "s-db", "NodeID": "pi", "Slot": 1, "Status": { "State": "running" } },
        ]));

        SwarmCluster::new(swarm, &nodes, &services, &running)
    }

    #[test]
    fn lists_this_node_first_then_the_managers_then_the_workers_by_hostname() {
        let cluster = cluster();
        let hostnames: Vec<&str> = cluster
            .nodes
            .iter()
            .map(|node| node.hostname.as_str())
            .collect();

        assert_eq!(cluster.id, "c1");
        assert_eq!(cluster.current_node_id, "pi");
        assert_eq!(cluster.managers, 2);
        assert_eq!(cluster.fault_tolerance(), 0);
        assert_eq!(hostnames, ["pi", "nas", "alpha", "zeta"]);
    }

    #[test]
    fn describes_each_node_with_its_tasks_its_labels_and_its_actions() {
        let cluster = cluster();
        let [pi, nas, alpha, zeta] = cluster.nodes.as_slice() else {
            panic!("four nodes");
        };

        assert_eq!(nas.state.role, NodeRole::Leader);
        assert_eq!(nas.tasks, 1);
        assert_eq!(nas.engine_version, "29.0.0");
        assert_eq!(nas.labels["storage"], "ssd");
        assert_eq!(nas.engine_labels["gpu"], "nvidia");
        assert_eq!(nas.actions, [NodeAction::Demote, NodeAction::Drain]);
        assert_eq!(pi.state.role, NodeRole::Manager);
        assert_eq!(alpha.state.status, NodeStatus::Down);
        assert_eq!(
            alpha.actions,
            [NodeAction::Promote, NodeAction::Drain, NodeAction::Remove]
        );
        assert_eq!(zeta.state.availability, NodeAvailability::Drain);
        assert!(zeta.labels.is_empty());
        assert!((zeta.cpus() - 4.0).abs() < f64::EPSILON);
        assert_eq!(zeta.memory_bytes, 8);
    }

    #[test]
    fn counts_each_stack_across_its_services_and_places_it_on_its_nodes() {
        let cluster = cluster();
        let [miniflux, whoami] = cluster.stacks.as_slice() else {
            panic!("two stacks");
        };

        assert_eq!(miniflux.name, "miniflux");
        assert_eq!(miniflux.health, StackHealth::Partial);
        assert_eq!((miniflux.running, miniflux.desired), (2, 3));
        assert_eq!(
            miniflux
                .placement
                .iter()
                .map(|place| (place.hostname.as_str(), place.tasks))
                .collect::<Vec<_>>(),
            [("pi", 1), ("nas", 1)]
        );
        assert_eq!(whoami.name, "whoami");
        assert_eq!(whoami.health, StackHealth::Stopped);
        assert!(whoami.placement.is_empty());
    }

    #[test]
    fn calls_a_stack_running_when_it_runs_every_task_it_should() {
        assert_eq!(StackHealth::of(0, 0), StackHealth::Stopped);
        assert_eq!(StackHealth::of(2, 2), StackHealth::Running);
        assert_eq!(StackHealth::of(3, 2), StackHealth::Running);
        assert_eq!(StackHealth::of(1, 2), StackHealth::Partial);
    }
}
