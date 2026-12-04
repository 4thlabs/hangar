//! What the core reads of the swarm becomes on the wire, with what the store adds to it: the installed apps that can
//! run in the swarm, deployed or not.

use std::collections::BTreeSet;

use hangar_api::{
    NodeAction, NodeAvailability, NodeRole, NodeStatus, StackHealth, StackPlacement, StackTask,
    SwarmCluster, SwarmNode, SwarmStack, SwarmView,
};
use hangar_core::{JoinRole, SwarmLocalState};

/// The conversions of what the core reads of the swarm.
pub(super) struct SwarmViews;

impl SwarmViews {
    /// `view`, its stacks marked manageable when `manageable`, the installed apps that can run in the swarm, names
    /// them, and one undeployed stack added for each of those no stack runs yet, as the Apps page lists every
    /// installed app, started or not.
    pub(super) fn view(view: &hangar_core::SwarmView, manageable: &BTreeSet<String>) -> SwarmView {
        match view {
            hangar_core::SwarmView::Outside { state, error } => match state {
                SwarmLocalState::Inactive => SwarmView::Inactive,
                SwarmLocalState::Pending => SwarmView::Pending,
                SwarmLocalState::Locked => SwarmView::Locked,
                SwarmLocalState::Error => SwarmView::Error {
                    reason: error.clone(),
                },
            },
            hangar_core::SwarmView::Worker { managers } => SwarmView::Worker {
                managers: managers.clone(),
            },
            hangar_core::SwarmView::Manager(cluster) => {
                SwarmView::Manager(Self::cluster(cluster, manageable))
            }
        }
    }

    fn cluster(cluster: &hangar_core::SwarmCluster, manageable: &BTreeSet<String>) -> SwarmCluster {
        let mut stacks: Vec<SwarmStack> = cluster
            .stacks
            .iter()
            .map(|stack| Self::stack(stack, manageable.contains(&stack.name)))
            .collect();
        let undeployed: Vec<SwarmStack> = manageable
            .iter()
            .filter(|app| !stacks.iter().any(|stack| stack.name == **app))
            .map(|app| SwarmStack {
                name: app.clone(),
                health: StackHealth::Undeployed,
                running: 0,
                desired: 0,
                placement: Vec::new(),
                manageable: true,
            })
            .collect();

        stacks.extend(undeployed);
        stacks.sort_by(|left, right| left.name.cmp(&right.name));

        SwarmCluster {
            id: cluster.id.clone(),
            current_node_id: cluster.current_node_id.clone(),
            managers: Self::count(cluster.managers),
            fault_tolerance: Self::count(cluster.fault_tolerance()),
            nodes: cluster.nodes.iter().map(Self::node).collect(),
            stacks,
        }
    }

    fn node(node: &hangar_core::SwarmNode) -> SwarmNode {
        SwarmNode {
            id: node.id.clone(),
            hostname: node.hostname.clone(),
            role: Self::role(node.state.role),
            status: Self::status(node.state.status),
            availability: Self::availability(node.state.availability),
            is_raft_member: node.state.is_raft_member,
            cpus: node.cpus(),
            memory_bytes: node.memory_bytes,
            engine_version: node.engine_version.clone(),
            labels: node.labels.clone(),
            engine_labels: node.engine_labels.clone(),
            tasks: Self::count(node.tasks),
            actions: node.actions.iter().copied().map(Self::action).collect(),
        }
    }

    fn stack(stack: &hangar_core::SwarmStack, manageable: bool) -> SwarmStack {
        SwarmStack {
            name: stack.name.clone(),
            health: match stack.health {
                hangar_core::StackHealth::Running => StackHealth::Running,
                hangar_core::StackHealth::Partial => StackHealth::Partial,
                hangar_core::StackHealth::Stopped => StackHealth::Stopped,
            },
            running: stack.running,
            desired: stack.desired,
            placement: stack
                .placement
                .iter()
                .map(|place| StackPlacement {
                    node_id: place.node_id.clone(),
                    hostname: place.hostname.clone(),
                    tasks: Self::count(place.tasks),
                })
                .collect(),
            manageable,
        }
    }

    /// A task of a stack.
    pub(super) fn task(task: hangar_core::StackTask) -> StackTask {
        StackTask {
            id: task.id,
            name: task.name,
            service: task.service,
            node: task.node,
            desired_state: task.desired_state,
            state: task.state,
            since: task.since,
            error: task.error,
        }
    }

    fn role(role: hangar_core::NodeRole) -> NodeRole {
        match role {
            hangar_core::NodeRole::Leader => NodeRole::Leader,
            hangar_core::NodeRole::Manager => NodeRole::Manager,
            hangar_core::NodeRole::Worker => NodeRole::Worker,
        }
    }

    fn status(status: hangar_core::NodeStatus) -> NodeStatus {
        match status {
            hangar_core::NodeStatus::Ready => NodeStatus::Ready,
            hangar_core::NodeStatus::Down => NodeStatus::Down,
            hangar_core::NodeStatus::Unknown => NodeStatus::Unknown,
            hangar_core::NodeStatus::Disconnected => NodeStatus::Disconnected,
        }
    }

    fn availability(availability: hangar_core::NodeAvailability) -> NodeAvailability {
        match availability {
            hangar_core::NodeAvailability::Active => NodeAvailability::Active,
            hangar_core::NodeAvailability::Pause => NodeAvailability::Pause,
            hangar_core::NodeAvailability::Drain => NodeAvailability::Drain,
        }
    }

    fn action(action: hangar_core::NodeAction) -> NodeAction {
        match action {
            hangar_core::NodeAction::Promote => NodeAction::Promote,
            hangar_core::NodeAction::Demote => NodeAction::Demote,
            hangar_core::NodeAction::Drain => NodeAction::Drain,
            hangar_core::NodeAction::Activate => NodeAction::Activate,
            hangar_core::NodeAction::Remove => NodeAction::Remove,
        }
    }

    /// An action the page asks for, as the core takes it.
    pub(super) fn core_action(action: NodeAction) -> hangar_core::NodeAction {
        match action {
            NodeAction::Promote => hangar_core::NodeAction::Promote,
            NodeAction::Demote => hangar_core::NodeAction::Demote,
            NodeAction::Drain => hangar_core::NodeAction::Drain,
            NodeAction::Activate => hangar_core::NodeAction::Activate,
            NodeAction::Remove => hangar_core::NodeAction::Remove,
        }
    }

    /// A role the page names, as the core takes it.
    pub(super) fn core_role(role: hangar_api::JoinRole) -> JoinRole {
        match role {
            hangar_api::JoinRole::Worker => JoinRole::Worker,
            hangar_api::JoinRole::Manager => JoinRole::Manager,
        }
    }

    /// A count, as the wire writes it.
    fn count(count: usize) -> u64 {
        u64::try_from(count).unwrap_or(u64::MAX)
    }
}
