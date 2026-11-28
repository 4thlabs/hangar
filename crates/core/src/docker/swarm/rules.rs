//! The rules of a node's changes: which apply to a node, and why the others do not.

use std::fmt;

use super::super::engine::NodeInfo;

/// A node's part in the cluster; the leader is the one manager the others follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NodeRole {
    /// The manager the others follow.
    Leader,
    /// A manager that follows the leader.
    Manager,
    /// A node that runs tasks and takes no part in the managers' decisions.
    Worker,
}

/// Whether the managers hear from a node, as `GET /nodes` reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NodeStatus {
    /// It answers.
    Ready,
    /// It stopped answering.
    Down,
    /// The managers do not know yet, or report a state Hangar does not know.
    Unknown,
    /// It left the network of the swarm.
    Disconnected,
}

/// Whether the scheduler may place tasks on a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NodeAvailability {
    /// It takes tasks.
    Active,
    /// It keeps its tasks and takes no new ones.
    Pause,
    /// Its tasks move to the other nodes, and it takes no new ones.
    Drain,
}

/// What Hangar can change on a node of the swarm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NodeAction {
    /// Makes a worker a manager.
    Promote,
    /// Makes a manager a worker.
    Demote,
    /// Moves its tasks to the other nodes, and places no new one on it.
    Drain,
    /// Lets the scheduler place tasks on it again.
    Activate,
    /// Takes it out of the swarm: a worker that is down.
    Remove,
}

/// Why an action does not apply to a node; see [`NodeState::refusal`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NodeRefusal {
    /// The node is already as the action would make it.
    AlreadyDone,
    /// The node is the last manager: demoting it would leave the cluster with none.
    LastManager,
    /// The node was promoted but never joined the managers' Raft group, which the daemon cannot demote it from; it can
    /// be removed.
    NotRaftMember,
    /// The node is a manager in the Raft group, which the daemon only removes once demoted.
    ManagerNotRemovable,
    /// The node is still ready: the daemon only removes one it lost.
    NodeNotDown,
}

/// The fields of a node that decide which actions apply to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeState {
    /// Its part in the cluster.
    pub role: NodeRole,
    /// Whether the managers hear from it.
    pub status: NodeStatus,
    /// Whether it takes tasks.
    pub availability: NodeAvailability,
    /// Whether it sits in the managers' Raft group. A promotion only records the wish: a node promoted while out of
    /// reach is a manager in name only until it joins, and the daemon then refuses to demote it.
    pub is_raft_member: bool,
}

impl NodeAction {
    /// Every action, in the order the page offers them.
    pub const ALL: [Self; 5] = [
        Self::Promote,
        Self::Demote,
        Self::Drain,
        Self::Activate,
        Self::Remove,
    ];

    /// Its name, as a request spells it: `promote`, `demote`, `drain`, `activate` or `remove`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Promote => "promote",
            Self::Demote => "demote",
            Self::Drain => "drain",
            Self::Activate => "activate",
            Self::Remove => "remove",
        }
    }
}

impl fmt::Display for NodeAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl NodeRefusal {
    /// Its name, in kebab case as the Waku version's: `already-done`, `last-manager`...
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AlreadyDone => "already-done",
            Self::LastManager => "last-manager",
            Self::NotRaftMember => "not-raft-member",
            Self::ManagerNotRemovable => "manager-not-removable",
            Self::NodeNotDown => "node-not-down",
        }
    }
}

impl fmt::Display for NodeRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl NodeRole {
    /// The role `GET /nodes` gives a node: the leader by its manager status, a manager by its spec.
    pub(crate) fn from_daemon(is_leader: bool, spec_role: Option<&str>) -> Self {
        if is_leader {
            return Self::Leader;
        }

        match spec_role {
            Some("manager") => Self::Manager,
            _ => Self::Worker,
        }
    }

    /// Whether it is a manager, the leader included.
    pub fn is_manager(self) -> bool {
        match self {
            Self::Leader | Self::Manager => true,
            Self::Worker => false,
        }
    }
}

impl NodeStatus {
    /// The status the daemon names, unknown for one Hangar does not know.
    pub(crate) fn from_daemon(state: &str) -> Self {
        match state {
            "ready" => Self::Ready,
            "down" => Self::Down,
            "disconnected" => Self::Disconnected,
            _ => Self::Unknown,
        }
    }
}

impl NodeAvailability {
    /// The availability the daemon names; active when it names none, as the daemon defaults it.
    pub(crate) fn from_daemon(availability: Option<&str>) -> Self {
        match availability {
            Some("pause") => Self::Pause,
            Some("drain") => Self::Drain,
            _ => Self::Active,
        }
    }
}

impl NodeState {
    /// The state of `node`, as `GET /nodes` lists it.
    pub(super) fn of(node: &NodeInfo) -> Self {
        let manager_status = node.manager_status.as_ref();

        Self {
            role: NodeRole::from_daemon(
                manager_status.is_some_and(|status| status.leader),
                node.spec.role.as_deref(),
            ),
            status: NodeStatus::from_daemon(&node.status.state),
            availability: NodeAvailability::from_daemon(node.spec.availability.as_deref()),
            // `GET /nodes` reads the manager status from the Raft group's members.
            is_raft_member: manager_status.is_some(),
        }
    }

    /// How many of `nodes` are members of the Raft group, which the quorum counts: not a node promoted that never
    /// joined it.
    pub(super) fn managers(nodes: &[NodeInfo]) -> usize {
        nodes
            .iter()
            .filter(|node| node.manager_status.is_some())
            .count()
    }

    /// Why `action` cannot run on this node, or `None` when it can. One rule for both the buttons the page offers and
    /// the check before the call, so that a stale page cannot do what the buttons would not.
    ///
    /// `managers` is how many members the Raft group has, this node included if it is one.
    ///
    /// ```
    /// use hangar_core::{NodeAction, NodeAvailability, NodeRefusal, NodeRole, NodeState, NodeStatus};
    ///
    /// let leader = NodeState {
    ///     role: NodeRole::Leader,
    ///     status: NodeStatus::Ready,
    ///     availability: NodeAvailability::Active,
    ///     is_raft_member: true,
    /// };
    ///
    /// assert_eq!(leader.refusal(NodeAction::Demote, 1), Some(NodeRefusal::LastManager));
    /// assert_eq!(leader.refusal(NodeAction::Demote, 3), None);
    /// ```
    pub fn refusal(&self, action: NodeAction, managers: usize) -> Option<NodeRefusal> {
        let is_manager = self.role.is_manager();

        match action {
            NodeAction::Promote => is_manager.then_some(NodeRefusal::AlreadyDone),
            NodeAction::Demote => {
                if !is_manager {
                    return Some(NodeRefusal::AlreadyDone);
                }

                // Swarmkit demotes by leaving Raft, which a manager in name only cannot do; it can be removed.
                if !self.is_raft_member {
                    return Some(NodeRefusal::NotRaftMember);
                }

                (managers <= 1).then_some(NodeRefusal::LastManager)
            }
            NodeAction::Drain => {
                (self.availability == NodeAvailability::Drain).then_some(NodeRefusal::AlreadyDone)
            }
            NodeAction::Activate => {
                (self.availability == NodeAvailability::Active).then_some(NodeRefusal::AlreadyDone)
            }
            NodeAction::Remove => {
                // The daemon refuses to remove a manager still in the Raft group: it must be demoted first. A demoted
                // node still leaving it is a worker already, and goes.
                if is_manager && self.is_raft_member {
                    return Some(NodeRefusal::ManagerNotRemovable);
                }

                // Without `force`, the daemon only refuses a ready node; one it lost track of goes too.
                (self.status == NodeStatus::Ready).then_some(NodeRefusal::NodeNotDown)
            }
        }
    }

    /// The actions that apply to this node, in the order of [`NodeAction::ALL`].
    pub fn actions(&self, managers: usize) -> Vec<NodeAction> {
        NodeAction::ALL
            .into_iter()
            .filter(|action| self.refusal(*action, managers).is_none())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(role: NodeRole, status: NodeStatus, availability: NodeAvailability) -> NodeState {
        NodeState {
            role,
            status,
            availability,
            is_raft_member: role.is_manager(),
        }
    }

    #[test]
    fn offers_a_ready_worker_its_promotion_and_its_drain() {
        let worker = node(
            NodeRole::Worker,
            NodeStatus::Ready,
            NodeAvailability::Active,
        );

        assert_eq!(worker.actions(1), [NodeAction::Promote, NodeAction::Drain]);
        assert_eq!(
            worker.refusal(NodeAction::Demote, 1),
            Some(NodeRefusal::AlreadyDone)
        );
        assert_eq!(
            worker.refusal(NodeAction::Remove, 1),
            Some(NodeRefusal::NodeNotDown)
        );
    }

    #[test]
    fn keeps_the_last_manager_and_demotes_one_of_several() {
        let leader = node(
            NodeRole::Leader,
            NodeStatus::Ready,
            NodeAvailability::Active,
        );

        assert_eq!(
            leader.refusal(NodeAction::Demote, 1),
            Some(NodeRefusal::LastManager)
        );
        assert_eq!(leader.refusal(NodeAction::Demote, 2), None);
        assert_eq!(
            leader.refusal(NodeAction::Promote, 2),
            Some(NodeRefusal::AlreadyDone)
        );
    }

    #[test]
    fn removes_a_manager_in_name_only_but_never_demotes_it() {
        let promoted = NodeState {
            is_raft_member: false,
            ..node(
                NodeRole::Manager,
                NodeStatus::Down,
                NodeAvailability::Active,
            )
        };

        assert_eq!(
            promoted.refusal(NodeAction::Demote, 3),
            Some(NodeRefusal::NotRaftMember)
        );
        assert_eq!(promoted.refusal(NodeAction::Remove, 3), None);
    }

    #[test]
    fn removes_no_manager_of_the_raft_group_even_down() {
        let manager = node(
            NodeRole::Manager,
            NodeStatus::Down,
            NodeAvailability::Active,
        );

        assert_eq!(
            manager.refusal(NodeAction::Remove, 3),
            Some(NodeRefusal::ManagerNotRemovable)
        );
    }

    #[test]
    fn removes_a_worker_the_managers_lost_whatever_its_status_says() {
        for status in [
            NodeStatus::Down,
            NodeStatus::Unknown,
            NodeStatus::Disconnected,
        ] {
            let worker = node(NodeRole::Worker, status, NodeAvailability::Drain);

            assert_eq!(worker.refusal(NodeAction::Remove, 1), None, "{status:?}");
        }
    }

    #[test]
    fn drains_an_active_or_paused_node_and_activates_a_drained_or_paused_one() {
        let paused = node(NodeRole::Worker, NodeStatus::Ready, NodeAvailability::Pause);
        let drained = node(NodeRole::Worker, NodeStatus::Ready, NodeAvailability::Drain);

        assert_eq!(paused.refusal(NodeAction::Drain, 1), None);
        assert_eq!(paused.refusal(NodeAction::Activate, 1), None);
        assert_eq!(
            drained.refusal(NodeAction::Drain, 1),
            Some(NodeRefusal::AlreadyDone)
        );
    }

    #[test]
    fn reads_the_role_status_and_availability_the_daemon_names() {
        assert_eq!(
            NodeRole::from_daemon(true, Some("manager")),
            NodeRole::Leader
        );
        assert_eq!(
            NodeRole::from_daemon(false, Some("manager")),
            NodeRole::Manager
        );
        assert_eq!(NodeRole::from_daemon(false, None), NodeRole::Worker);
        assert_eq!(NodeStatus::from_daemon("down"), NodeStatus::Down);
        assert_eq!(NodeStatus::from_daemon("rebooting"), NodeStatus::Unknown);
        assert_eq!(
            NodeAvailability::from_daemon(None),
            NodeAvailability::Active
        );
        assert_eq!(
            NodeAvailability::from_daemon(Some("drain")),
            NodeAvailability::Drain
        );
    }
}
