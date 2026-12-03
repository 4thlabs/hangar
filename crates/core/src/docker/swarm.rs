//! The swarm this daemon belongs to, through the Engine API: the cluster as a manager sees it, or what a node outside
//! one knows, its nodes and the few changes a homelab makes to them, creating or joining a swarm, its join tokens, the
//! tasks of a stack and the logs of a service. Compose containers are never part of it.
//!
//! The stacks themselves are deployed and removed by `docker stack`, which [`Stacks`](crate::Stacks) runs.

mod error;
mod labels;
mod logs;
mod membership;
mod nodes;
mod rules;
mod tasks;
mod view;

use std::collections::HashMap;

pub use error::SwarmError;
pub use labels::LabelChanges;
pub use membership::{JoinCommands, JoinRequest, JoinRole};
pub use rules::{NodeAction, NodeAvailability, NodeRefusal, NodeRole, NodeState, NodeStatus};
pub use tasks::StackTask;
pub use view::{
    StackHealth, StackPlacement, StackPresence, SwarmCluster, SwarmLocalState, SwarmNode,
    SwarmStack, SwarmView,
};

use super::engine::{EngineMessage, NodeInfo, ServiceInfo, TaskInfo};

/// The label `docker stack deploy` puts on every service of a stack.
const STACK_LABEL: &str = "com.docker.stack.namespace";

/// The stack `service` belongs to, or the service itself outside a stack.
fn stack_name(service: &ServiceInfo) -> &str {
    service
        .spec
        .labels
        .get(STACK_LABEL)
        .map_or_else(|| service_name(service), String::as_str)
}

/// A service's name, `<stack>_<service>` for one of a stack; its id when it has none.
fn service_name(service: &ServiceInfo) -> &str {
    if service.spec.name.is_empty() {
        &service.id
    } else {
        &service.spec.name
    }
}

/// A task's name, as `docker service ps` prints it: `<service>.<slot>`, or `<service>.<node id>` for a task of a
/// `global` service, which has no slot.
fn task_name(service: &str, task: &TaskInfo) -> String {
    match (task.slot, &task.node_id) {
        (Some(slot), _) => format!("{service}.{slot}"),
        (None, Some(node_id)) => format!("{service}.{node_id}"),
        (None, None) => service.to_owned(),
    }
}

/// A node's hostname; its id when it reports none.
fn hostname(node: &NodeInfo) -> &str {
    if node.description.hostname.is_empty() {
        &node.id
    } else {
        &node.description.hostname
    }
}

/// Each node's hostname, by node id.
fn hostnames(nodes: &[NodeInfo]) -> HashMap<&str, &str> {
    nodes
        .iter()
        .map(|node| (node.id.as_str(), hostname(node)))
        .collect()
}

/// The JSON of the filters of `GET /tasks` that keep the tasks of `services`, by id, and those `desired` to run alone
/// when it is set.
fn task_filters<'a>(services: impl IntoIterator<Item = &'a str>, desired: Option<&str>) -> String {
    let mut filters = serde_json::Map::new();
    let services: Vec<&str> = services.into_iter().collect();

    if !services.is_empty() {
        filters.insert("service".to_owned(), services.into());
    }

    if let Some(desired) = desired {
        filters.insert("desired-state".to_owned(), vec![desired].into());
    }

    serde_json::Value::Object(filters).to_string()
}

/// The error of a call of the swarm: the daemon's refusal, with its status and its message, when it answered
/// one, else the failure of the call.
fn rejected(action: &'static str, error: quoll::Error<EngineMessage>) -> SwarmError {
    match (error.status(), error.detail()) {
        (Some(status), Some(detail)) if !detail.message.is_empty() => SwarmError::Rejected {
            action,
            status: status.as_u16(),
            message: detail.message.clone(),
        },
        _ => SwarmError::Docker(super::DockerError::daemon(action, error)),
    }
}

#[cfg(test)]
mod tests {
    use http::StatusCode;

    use super::*;

    fn task(slot: Option<u64>, node_id: Option<&str>) -> TaskInfo {
        TaskInfo {
            slot,
            node_id: node_id.map(str::to_owned),
            ..TaskInfo::default()
        }
    }

    #[test]
    fn names_a_task_by_its_slot_else_by_its_node() {
        assert_eq!(
            task_name("miniflux_db", &task(Some(1), Some("n1"))),
            "miniflux_db.1"
        );
        assert_eq!(
            task_name("glance_agent", &task(None, Some("n1"))),
            "glance_agent.n1"
        );
    }

    #[test]
    fn files_a_service_under_its_stack_else_under_its_own_name() {
        let mut service = ServiceInfo {
            id: "s1".to_owned(),
            ..ServiceInfo::default()
        };

        assert_eq!(stack_name(&service), "s1");

        service.spec.name = "whoami".to_owned();
        assert_eq!(stack_name(&service), "whoami");

        service
            .spec
            .labels
            .insert(STACK_LABEL.to_owned(), "miniflux".to_owned());
        assert_eq!(stack_name(&service), "miniflux");
    }

    #[test]
    fn filters_the_tasks_by_service_and_by_desired_state() {
        assert_eq!(
            task_filters(["s1", "s2"], Some("running")),
            r#"{"desired-state":["running"],"service":["s1","s2"]}"#
        );
        assert_eq!(task_filters([], None), "{}");
    }

    #[test]
    fn keeps_the_daemon_s_message_as_its_refusal() {
        let refused = quoll::Error::answered(
            StatusCode::SERVICE_UNAVAILABLE,
            EngineMessage {
                message: "This node is not a swarm manager.".to_owned(),
            },
        );

        let SwarmError::Rejected {
            status, message, ..
        } = rejected("read the join tokens", refused)
        else {
            panic!("a refusal");
        };

        assert_eq!(status, 503);
        assert_eq!(message, "This node is not a swarm manager.");
        let silent = quoll::Error::answered(
            StatusCode::BAD_GATEWAY,
            EngineMessage {
                message: String::new(),
            },
        );

        assert!(matches!(
            rejected("create a swarm", silent),
            SwarmError::Docker(_)
        ));
    }
}
