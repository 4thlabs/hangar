//! The logs of a service of a stack, every task on every node, each line labelled with its task and node as
//! `docker service logs` labels it.

use std::collections::HashMap;

use futures::{Stream, StreamExt, try_join};

use super::super::engine::{NO_FILTER, Nodes as _, ServiceLogs, Services as _, Tasks as _};
use super::super::logs::TAIL;
use super::super::{Docker, DockerError};
use super::{SwarmError, hostnames, rejected, service_name, stack_name, task_filters, task_name};

/// What a failed read of a service's log says it was doing.
const FOLLOWING: &str = "follow a service's logs";

/// The key of the line's context that names its task.
const TASK_KEY: &str = "com.docker.swarm.task.id";

/// How much of an unknown task's id is shown, as `docker service ps` shortens it.
const SHORT_ID: usize = 12;

/// The labels of a service's tasks, `<task>@<hostname>`, by task id, for the tasks known when its log was opened.
#[derive(Debug, Clone, Default)]
struct TaskLabels(HashMap<String, String>);

impl TaskLabels {
    /// `line`, a line of `GET /services/{id}/logs` asked with `timestamps` and `details`, its context swapped for the
    /// label of its task, as `docker service logs` prints it:
    ///
    /// ```text
    /// 2026-11-28T10:00:00.000Z com.docker.swarm.node.id=n1,com.docker.swarm.service.id=s1,com.docker.swarm.task.id=t1 ready
    /// 2026-11-28T10:00:00.000Z miniflux_miniflux.1@nas | ready
    /// ```
    ///
    /// A line without such a context is left as it is, and a task started after the log was opened shows by its
    /// short id.
    fn label(&self, line: &str) -> String {
        let Some((timestamp, rest)) = line.split_once(' ') else {
            return line.to_owned();
        };
        let (context, message) = rest.split_once(' ').unwrap_or((rest, ""));
        let task = context
            .split(',')
            .filter_map(|pair| pair.split_once('='))
            .find_map(|(key, value)| (key == TASK_KEY).then_some(value));
        let Some(task) = task.filter(|task| !task.is_empty()) else {
            return line.to_owned();
        };
        let label = self
            .0
            .get(task)
            .map_or_else(|| task.chars().take(SHORT_ID).collect(), String::clone);

        format!("{timestamp} {label} | {message}")
    }
}

impl Docker {
    /// The log of the service `service`, its full name `<stack>_<service>`, of the stack `stack`, followed: every task
    /// on every node, the last `tail` lines of each task, 200 when none, then each new one, stdout and stderr together,
    /// as `docker service logs --follow --tail`. Each line starts with the time the daemon read it, then the task and
    /// node it comes from, as `docker service logs` prints it:
    /// `2026-11-28T10:00:00.000000000Z miniflux_miniflux.1@nas | ready`. Dropping the stream stops following.
    ///
    /// # Errors
    ///
    /// [`SwarmError::UnknownService`] when the stack has no such service: no reading another stack's logs;
    /// [`SwarmError::Rejected`] when the daemon answers an error of its own, as on a node that is not a manager, with
    /// its status and its message, and [`SwarmError::Docker`] when it cannot be reached. The stream ends with a
    /// [`DockerError::Daemon`] when the daemon fails while it is followed.
    pub async fn service_logs(
        &self,
        stack: &str,
        service: &str,
        tail: Option<u32>,
    ) -> Result<impl Stream<Item = Result<String, DockerError>> + Send + 'static, SwarmError> {
        let listing = |error| rejected(FOLLOWING, error);
        let services = self
            .engine
            .services()
            .list(false, NO_FILTER)
            .await
            .map_err(listing)?;
        let Some(target) = services
            .iter()
            .find(|candidate| stack_name(candidate) == stack && service_name(candidate) == service)
        else {
            return Err(SwarmError::UnknownService {
                stack: stack.to_owned(),
                service: service.to_owned(),
            });
        };
        let filters = task_filters([target.id.as_str()], None);
        let (tasks, nodes) = try_join!(async { self.engine.tasks().list(&filters).await }, async {
            self.engine.nodes().list().await
        },)
        .map_err(listing)?;
        let hostnames = hostnames(&nodes);
        let labels = TaskLabels(
            tasks
                .iter()
                .map(|task| {
                    let node = task
                        .node_id
                        .as_deref()
                        .and_then(|node_id| hostnames.get(node_id).copied())
                        .unwrap_or_default();

                    (
                        task.id.clone(),
                        format!("{}@{node}", task_name(service, task)),
                    )
                })
                .collect(),
        );
        let output = self
            .engine
            .services()
            .logs(
                &target.id,
                &ServiceLogs {
                    follow: true,
                    stdout: true,
                    stderr: true,
                    timestamps: true,
                    details: true,
                    tail: tail.unwrap_or(TAIL),
                },
            )
            .await
            .map_err(listing)?;

        Ok(Self::follow_lines(output, FOLLOWING)
            .map(move |line| line.map(|line| labels.label(&line))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels() -> TaskLabels {
        TaskLabels(HashMap::from([(
            "t1".to_owned(),
            "miniflux_miniflux.1@nas".to_owned(),
        )]))
    }

    #[test]
    fn labels_a_line_with_its_task_and_node() {
        let line = "2026-11-28T10:00:00.000Z com.docker.swarm.node.id=n1,com.docker.swarm.service.id=s1,\
                    com.docker.swarm.task.id=t1 ready to serve";

        assert_eq!(
            labels().label(line),
            "2026-11-28T10:00:00.000Z miniflux_miniflux.1@nas | ready to serve"
        );
    }

    #[test]
    fn shows_a_task_started_since_by_its_short_id() {
        let line = "2026-11-28T10:00:00.000Z com.docker.swarm.task.id=0123456789abcdefghij ready";

        assert_eq!(
            labels().label(line),
            "2026-11-28T10:00:00.000Z 0123456789ab | ready"
        );
    }

    #[test]
    fn leaves_a_line_with_no_task_as_it_is() {
        for line in [
            "2026-11-28T10:00:00.000Z the rest of a long line",
            "no-space",
            "2026-11-28T10:00:00.000Z com.docker.swarm.task.id= empty",
        ] {
            assert_eq!(labels().label(line), line);
        }
    }

    #[test]
    fn labels_a_line_with_no_message() {
        assert_eq!(
            labels().label("2026-11-28T10:00:00.000Z com.docker.swarm.task.id=t1"),
            "2026-11-28T10:00:00.000Z miniflux_miniflux.1@nas | "
        );
    }
}
