//! A stack's deploy: `docker stack deploy` of an installed app, on its own, whoever reads its output, which goes to the
//! page as it comes, masked of the secrets it may echo and of docker's repeated lines, then an end once the swarm was
//! read again and the end notified.

use std::sync::Arc;

use futures::stream;
use hangar_api::{
    ErrorCode, ErrorDetail, NotificationLevel, NotificationMessage, StackDeployEvent,
};
use hangar_core::{Output, Secrets, StackCommand};
use quoll::{Events, Result};
use tokio::sync::mpsc;

use super::SwarmState;
use crate::app_locks::AppClaim;
use crate::failure::Failure;
use crate::notifications::Notification;

/// The lines of docker a deploy takes at a time before its run waits for it.
const LINES: usize = 64;

/// Drops each line the same as the one before it, its trailing blanks aside: without a terminal, `docker stack
/// deploy` prints each refresh of its progress anew, as `overall progress: 0 out of 2 tasks`, dozens of times, where a
/// terminal would draw it again in place.
#[derive(Debug, Default)]
struct RepeatedLines {
    previous: Option<String>,
}

impl RepeatedLines {
    /// `line`, unless it repeats the one before it.
    fn keep(&mut self, line: String) -> Option<String> {
        let trimmed = line.trim_end();

        if self.previous.as_deref() == Some(trimmed) {
            return None;
        }

        self.previous = Some(trimmed.to_owned());

        Some(line)
    }
}

impl SwarmState {
    /// Starts the deploy of the stack of `stack`, an installed app that can run in the swarm, holding it, and gives its
    /// output from its start: its command line, its lines, then its end. It goes on once the stream is dropped.
    ///
    /// # Errors
    ///
    /// A 404, `swarm.not_swarm_app`, for an app that is not installed with a `compose.swarm.yml`, and a 409,
    /// `compose.app_busy`, while another command holds its stack.
    pub(super) async fn deploy(self: &Arc<Self>, stack: &str) -> Result<Events<StackDeployEvent>> {
        self.require_manageable(stack).await?;

        let claim = self.locks.claim_stack(stack)?;
        let secrets = self.secrets().await;
        let command = StackCommand::Deploy(Vec::new());
        // Unbounded: a page that reads slowly must not hold the deploy up, and a deploy prints little.
        let (events, receiver) = mpsc::unbounded_channel();

        // The receiver is held here: the first event cannot fail.
        let _ = events.send(StackDeployEvent::Started {
            command_line: command.command_line(stack),
        });

        tracing::info!(%stack, "a stack's deploy starts");
        tokio::spawn(Arc::clone(self).run_deploy(stack.to_owned(), claim, secrets, events));

        let output = stream::unfold(receiver, |mut receiver| async move {
            let event = receiver.recv().await?;

            Some((event, receiver))
        });

        Ok(Events::new(output))
    }

    /// Runs the deploy, sends its lines, then reads the swarm again, so that the page that reads it on the end is
    /// served the new services, notifies the end, and sends it. `claim` holds the stack until then.
    async fn run_deploy(
        self: Arc<Self>,
        stack: String,
        claim: AppClaim,
        secrets: Secrets,
        events: mpsc::UnboundedSender<StackDeployEvent>,
    ) {
        let (lines, mut printed) = mpsc::channel::<Vec<u8>>(LINES);
        let forward = {
            let events = events.clone();

            tokio::spawn(async move {
                let mut repeated = RepeatedLines::default();

                while let Some(line) = printed.recv().await {
                    let line = String::from_utf8_lossy(&line);
                    let line =
                        secrets.mask(&Failure::redacted(line.trim_end_matches(['\n', '\r'])));

                    if let Some(line) = repeated.keep(line) {
                        // A page that left does not stop the deploy.
                        let _ = events.send(StackDeployEvent::Line { line });
                    }
                }
            })
        };
        let deployed = self
            .stacks
            .run(
                &stack,
                &StackCommand::Deploy(Vec::new()),
                Output::Lines(lines),
            )
            .await;

        // A deploy seeds the variables the app references, whatever it answered.
        self.files.changed().await;
        // Its lines first: they come before the end.
        let _ = forward.await;
        self.docker.settle_swarm().await;
        drop(claim);

        let error = deployed
            .err()
            .map(|error| Self::stack_failed(&stack, &error, Self::deploy_failed));
        let (level, message) = match &error {
            None => (
                NotificationLevel::Success,
                NotificationMessage::StackDeployed {
                    stack: stack.clone(),
                },
            ),
            Some(_) => (
                NotificationLevel::Error,
                NotificationMessage::StackDeployFailed {
                    stack: stack.clone(),
                },
            ),
        };

        tracing::info!(%stack, succeeded = error.is_none(), "a stack's deploy ended");
        self.notifier.notify(Notification {
            level,
            message,
            href: Some(Self::HREF.to_owned()),
            dedupe_key: None,
        });

        let _ = events.send(StackDeployEvent::End {
            error: error.map(ErrorDetail::from),
        });
    }

    /// The code of a deploy that failed.
    fn deploy_failed(stack: &str) -> ErrorCode {
        ErrorCode::DeployFailed {
            stack: stack.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::RepeatedLines;

    #[test]
    fn drops_a_line_that_repeats_the_one_before_it_alone() {
        let mut repeated = RepeatedLines::default();
        let kept: Vec<String> = [
            "overall progress: 0 out of 2 tasks",
            "overall progress: 0 out of 2 tasks ",
            "1/2: running",
            "overall progress: 0 out of 2 tasks",
        ]
        .into_iter()
        .filter_map(|line| repeated.keep(line.to_owned()))
        .collect();

        assert_eq!(
            kept,
            [
                "overall progress: 0 out of 2 tasks",
                "1/2: running",
                "overall progress: 0 out of 2 tasks"
            ]
        );
    }
}
