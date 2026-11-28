//! The changes to a node: its role, its availability, its removal and its labels, each checked against the daemon's
//! list as it is now rather than against what the page read.

use super::super::Docker;
use super::super::engine::{NodeInfo, NodeSpec, Nodes as _};
use super::labels::LabelChanges;
use super::rules::{NodeAction, NodeState};
use super::{SwarmError, rejected};

impl Docker {
    /// Promotes, demotes, drains, reactivates or removes the node `node_id`, once [`NodeState::refusal`] allows it on
    /// the daemon's list of now. A change sends the node's whole spec back, at the version it was read at; a removal
    /// is not forced, so that the daemon refuses a node that is still ready.
    ///
    /// # Errors
    ///
    /// [`SwarmError::UnknownNode`] for a node the swarm does not have, [`SwarmError::Refused`] when the action does
    /// not apply to it, [`SwarmError::Rejected`] when the daemon refuses it, as a demotion that would cost the cluster
    /// its quorum or a node that changed since the list, and [`SwarmError::Docker`] when the daemon cannot be reached.
    pub async fn change_node(&self, node_id: &str, action: NodeAction) -> Result<(), SwarmError> {
        let nodes = self.swarm_nodes().await?;
        let target = Self::node(&nodes, node_id)?;

        if let Some(refusal) = NodeState::of(target).refusal(action, NodeState::managers(&nodes)) {
            return Err(SwarmError::Refused {
                node: node_id.to_owned(),
                action,
                refusal,
            });
        }

        let mut spec = target.spec.clone();

        match action {
            NodeAction::Promote => spec.role = Some("manager".to_owned()),
            NodeAction::Demote => spec.role = Some("worker".to_owned()),
            NodeAction::Drain => spec.availability = Some("drain".to_owned()),
            NodeAction::Activate => spec.availability = Some("active".to_owned()),
            NodeAction::Remove => {
                tracing::info!(node = %node_id, "removing a swarm node");

                return self
                    .engine
                    .nodes()
                    .remove(&target.id)
                    .await
                    .map_err(|error| rejected("remove a swarm node", error));
            }
        }

        tracing::info!(node = %node_id, %action, "changing a swarm node");
        self.update_node(target, &spec, "change a swarm node").await
    }

    /// Changes the labels of the node `node_id`, over those the daemon has now: any node takes them, one that is down
    /// included, as its spec lives with the managers.
    ///
    /// # Errors
    ///
    /// The errors of [`LabelChanges::check`], before anything is sent; [`SwarmError::UnknownNode`] for a node the
    /// swarm does not have, [`SwarmError::Rejected`] when the daemon refuses the change, as for a node that changed
    /// since the list, and [`SwarmError::Docker`] when the daemon cannot be reached.
    pub async fn change_node_labels(
        &self,
        node_id: &str,
        changes: &LabelChanges,
    ) -> Result<(), SwarmError> {
        changes.check()?;

        let nodes = self.swarm_nodes().await?;
        let target = Self::node(&nodes, node_id)?;
        let mut spec = target.spec.clone();

        spec.labels = Some(changes.applied_to(&spec.labels.unwrap_or_default()));

        tracing::info!(node = %node_id, "changing the labels of a swarm node");
        self.update_node(target, &spec, "change the labels of a swarm node")
            .await
    }

    /// The nodes of the swarm, as the daemon lists them now.
    async fn swarm_nodes(&self) -> Result<Vec<NodeInfo>, SwarmError> {
        self.engine
            .nodes()
            .list()
            .await
            .map_err(|error| rejected("list the swarm's nodes", error))
    }

    /// The node `node_id` of `nodes`.
    fn node<'a>(nodes: &'a [NodeInfo], node_id: &str) -> Result<&'a NodeInfo, SwarmError> {
        nodes
            .iter()
            .find(|node| node.id == node_id)
            .ok_or_else(|| SwarmError::UnknownNode {
                node: node_id.to_owned(),
            })
    }

    /// Sends `spec` as the whole spec of `node`, at the version it was read at.
    async fn update_node(
        &self,
        node: &NodeInfo,
        spec: &NodeSpec,
        action: &'static str,
    ) -> Result<(), SwarmError> {
        self.engine
            .nodes()
            .update(&node.id, node.version.index, spec)
            .await
            .map_err(|error| rejected(action, error))
    }
}
