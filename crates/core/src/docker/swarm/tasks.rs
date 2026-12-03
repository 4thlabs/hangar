//! The tasks of a stack, current and past, as `docker stack ps` lists them.

use futures::try_join;

use super::super::Docker;
use super::super::engine::{
    NO_FILTER, Nodes as _, ServiceInfo, Services as _, TaskInfo, Tasks as _,
};
use super::{SwarmError, hostnames, rejected, service_name, stack_name, task_filters, task_name};

/// One task of a stack, current or past.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct StackTask {
    /// Its id.
    pub id: String,
    /// `<service>.<slot>`, or `<service>.<node id>` for a task of a `global` service.
    pub name: String,
    /// The service it runs, by name: `<stack>_<service>` for a stack.
    pub service: String,
    /// The hostname of the node it was placed on; empty while it is not assigned to one.
    pub node: String,
    /// The state the managers want it in: `running`, `shutdown`...
    pub desired_state: String,
    /// The state it is in: `running`, `failed`, `rejected`...
    pub state: String,
    /// When it reached `state`, in RFC 3339.
    pub since: String,
    /// Why it failed, as the daemon puts it; empty otherwise.
    pub error: String,
}

impl StackTask {
    /// The tasks of `tasks`, their services among `services` and their nodes' hostnames from `hostnames`, by name, then
    /// the newest first.
    fn all(
        tasks: Vec<TaskInfo>,
        services: &[&ServiceInfo],
        hostnames: &std::collections::HashMap<&str, &str>,
    ) -> Vec<Self> {
        let mut described: Vec<Self> = tasks
            .into_iter()
            .map(|task| {
                let service = services
                    .iter()
                    .find(|service| service.id == task.service_id)
                    .map_or(task.service_id.as_str(), |service| service_name(service))
                    .to_owned();
                let node = task
                    .node_id
                    .as_deref()
                    .map(|node_id| hostnames.get(node_id).copied().unwrap_or(node_id))
                    .unwrap_or_default()
                    .to_owned();

                Self {
                    name: task_name(&service, &task),
                    id: task.id,
                    service,
                    node,
                    desired_state: task.desired_state,
                    state: task.status.state,
                    since: task.status.timestamp,
                    error: task.status.err,
                }
            })
            .collect();

        described.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| b.since.cmp(&a.since)));

        described
    }
}

impl Docker {
    /// Every task of the stack `stack`, or of the service by that name outside a stack, current and past: the failed
    /// attempts are what explains a partial stack. By name, then the newest first; none for a stack that does not run.
    ///
    /// # Errors
    ///
    /// [`SwarmError::Rejected`] when the daemon answers an error of its own, as `This node is not a swarm manager.`
    /// with a 503, and [`SwarmError::Docker`] when it cannot be reached.
    pub async fn stack_tasks(&self, stack: &str) -> Result<Vec<StackTask>, SwarmError> {
        let listing = |error| rejected("list a stack's tasks", error);
        let services = self
            .engine
            .services()
            .list(false, NO_FILTER)
            .await
            .map_err(listing)?;
        let services: Vec<&ServiceInfo> = services
            .iter()
            .filter(|service| stack_name(service) == stack)
            .collect();

        if services.is_empty() {
            return Ok(Vec::new());
        }

        let filters = task_filters(services.iter().map(|service| service.id.as_str()), None);
        let (tasks, nodes) = try_join!(async { self.engine.tasks().list(&filters).await }, async {
            self.engine.nodes().list().await
        },)
        .map_err(listing)?;

        Ok(StackTask::all(tasks, &services, &hostnames(&nodes)))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use serde_json::json;

    use super::*;

    #[test]
    fn names_each_task_after_its_service_and_lists_the_newest_attempt_first() {
        let service: ServiceInfo = serde_json::from_value(json!({
            "ID": "s-db",
            "Spec": { "Name": "miniflux_db", "Labels": { "com.docker.stack.namespace": "miniflux" } },
        }))
        .expect("a service");
        let tasks: Vec<TaskInfo> = serde_json::from_value(json!([
            {
                "ID": "t1", "ServiceID": "s-db", "NodeID": "n1", "Slot": 1, "DesiredState": "shutdown",
                "Status": { "State": "failed", "Timestamp": "2026-11-28T10:00:00Z", "Err": "exit 1" },
            },
            {
                "ID": "t2", "ServiceID": "s-db", "NodeID": "n1", "Slot": 1, "DesiredState": "running",
                "Status": { "State": "running", "Timestamp": "2026-11-28T10:01:00Z" },
            },
            { "ID": "t3", "ServiceID": "s-db", "Slot": 2, "DesiredState": "running", "Status": { "State": "pending" } },
        ]))
        .expect("tasks");
        let hostnames = HashMap::from([("n1", "nas")]);

        let described = StackTask::all(tasks, &[&service], &hostnames);

        assert_eq!(
            described
                .iter()
                .map(|task| (task.id.as_str(), task.name.as_str(), task.node.as_str()))
                .collect::<Vec<_>>(),
            [
                ("t2", "miniflux_db.1", "nas"),
                ("t1", "miniflux_db.1", "nas"),
                ("t3", "miniflux_db.2", "")
            ]
        );
        assert_eq!(described[1].error, "exit 1");
        assert_eq!(described[1].desired_state, "shutdown");
        assert_eq!(described[0].service, "miniflux_db");
    }
}
