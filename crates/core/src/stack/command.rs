//! The `docker stack` commands Hangar runs on an app, and the order they run over several.

use std::fmt;

use super::StackError;

/// A `docker stack` command on an app's stack, from a short verb, so that the caller never writes its files nor its
/// name, which is the app's id. Each carries the arguments passed through to docker, after Hangar's own.
///
/// | Command                  | Runs                                                                                  |
/// | ------------------------ | ------------------------------------------------------------------------------------- |
/// | `deploy [args]`          | `docker stack deploy -c compose.yml -c compose.swarm.yml --detach=false …args <app>`  |
/// | `config [args]`          | `docker stack config -c compose.yml -c compose.swarm.yml …args`                       |
/// | `rm [args]`              | `docker stack rm …args <app>`                                                         |
/// | `ps [args]`              | `docker stack ps …args <app>`                                                         |
/// | `services [args]`        | `docker stack services …args <app>`                                                   |
/// | `logs <service> [args]`  | `docker service logs …args <app>_<service>`: `docker stack` has no logs               |
///
/// A service named with its stack's prefix already, `<app>_<service>` as `docker stack services` lists it, keeps it.
///
/// ```
/// use hangar_core::StackCommand;
///
/// let words = |line: &str| line.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
///
/// assert_eq!(StackCommand::parse(words("deploy --prune"))?, StackCommand::Deploy(words("--prune")));
/// assert_eq!(
///     StackCommand::parse(words("logs db -f"))?,
///     StackCommand::Logs { service: "db".to_owned(), args: words("-f") }
/// );
/// assert_eq!(
///     StackCommand::Deploy(Vec::new()).command_line("miniflux"),
///     "docker stack deploy -c compose.yml -c compose.swarm.yml --detach=false miniflux"
/// );
/// # Ok::<(), hangar_core::StackError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum StackCommand {
    /// Deploys the stack, or updates it, and waits for its replicas to run: `--detach=false` comes before the
    /// arguments, so that a caller's own `--detach` wins.
    Deploy(Vec<String>),
    /// Prints the two files merged, as Swarm reads them.
    Config(Vec<String>),
    /// Removes the stack: its services, networks, configs and secrets.
    Rm(Vec<String>),
    /// Lists its tasks.
    Ps(Vec<String>),
    /// Lists its services.
    Services(Vec<String>),
    /// Prints the logs of one of its services, named as in its compose files.
    Logs {
        /// The service, as in its compose files: `db` for `<app>_db`.
        service: String,
        /// The arguments of `docker service logs`.
        args: Vec<String>,
    },
}

/// The order a command runs over several apps in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Order {
    /// One at a time, in the order given, so that a reverse proxy listed first comes up first.
    Forward,
    /// One at a time, in reverse, so that it goes last.
    Reverse,
    /// All at once.
    Parallel,
}

impl StackCommand {
    /// The verbs, as [`parse`](Self::parse) reads them.
    const VERBS: &str = "deploy, config, rm, ps, services or logs";

    /// The command that `words` spell, its verb first, then the arguments passed through: `logs` takes the service
    /// first.
    ///
    /// # Errors
    ///
    /// [`StackError::NoCommand`] for no word at all, [`StackError::UnknownCommand`] for a verb that is none of
    /// the commands, and [`StackError::MissingService`] for a `logs` that names no service.
    pub fn parse(words: Vec<String>) -> Result<Self, StackError> {
        let mut words = words.into_iter();
        let Some(verb) = words.next() else {
            return Err(StackError::NoCommand { verbs: Self::VERBS });
        };
        let args: Vec<String> = words.collect();

        match verb.as_str() {
            "deploy" => Ok(Self::Deploy(args)),
            "config" => Ok(Self::Config(args)),
            "rm" => Ok(Self::Rm(args)),
            "ps" => Ok(Self::Ps(args)),
            "services" => Ok(Self::Services(args)),
            "logs" => {
                let mut args = args.into_iter();
                let Some(service) = args.next().filter(|service| !service.starts_with('-')) else {
                    return Err(StackError::MissingService);
                };

                Ok(Self::Logs {
                    service,
                    args: args.collect(),
                })
            }
            _ => Err(StackError::UnknownCommand {
                verb,
                verbs: Self::VERBS,
            }),
        }
    }

    /// The command line, its files by their names alone, as a page shows it: `docker stack deploy -c compose.yml -c
    /// compose.swarm.yml --detach=false miniflux`.
    pub fn command_line(&self, app: &str) -> String {
        let args = self.docker_args(app, "compose.yml", "compose.swarm.yml");

        format!("docker {}", args.join(" "))
    }

    /// The arguments of `docker` for this command on the stack `app`, whose files are `compose` and `swarm`.
    pub(crate) fn docker_args(&self, app: &str, compose: &str, swarm: &str) -> Vec<String> {
        let files = ["-c", compose, "-c", swarm];
        let owned = |words: &[&str]| {
            words
                .iter()
                .map(|word| (*word).to_owned())
                .collect::<Vec<_>>()
        };

        match self {
            Self::Deploy(args) => [
                owned(&["stack", "deploy"]),
                owned(&files),
                owned(&["--detach=false"]),
                args.clone(),
                owned(&[app]),
            ]
            .concat(),
            Self::Config(args) => {
                [owned(&["stack", "config"]), owned(&files), args.clone()].concat()
            }
            Self::Rm(args) => [owned(&["stack", "rm"]), args.clone(), owned(&[app])].concat(),
            Self::Ps(args) => [owned(&["stack", "ps"]), args.clone(), owned(&[app])].concat(),
            Self::Services(args) => {
                [owned(&["stack", "services"]), args.clone(), owned(&[app])].concat()
            }
            Self::Logs { service, args } => [
                owned(&["service", "logs"]),
                args.clone(),
                vec![Self::service_name(app, service)],
            ]
            .concat(),
        }
    }

    /// The full name of the service `service` of the stack `app`, `<app>_<service>` as `docker stack deploy` names it;
    /// a name that carries the prefix already, as `docker stack services` lists it, is kept.
    fn service_name(app: &str, service: &str) -> String {
        if service.starts_with(&format!("{app}_")) {
            return service.to_owned();
        }

        format!("{app}_{service}")
    }

    /// The order this command runs over several apps in, as the Waku version's: `deploy` forwards, `rm` in
    /// reverse, any other on all of them at once.
    pub(crate) fn order(&self) -> Order {
        match self {
            Self::Deploy(_) => Order::Forward,
            Self::Rm(_) => Order::Reverse,
            Self::Config(_) | Self::Ps(_) | Self::Services(_) | Self::Logs { .. } => {
                Order::Parallel
            }
        }
    }
}

/// The command as `docker` names it, with the arguments passed through: `docker stack deploy --prune`.
impl fmt::Display for StackCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (command, args) = match self {
            Self::Deploy(args) => ("docker stack deploy", args),
            Self::Config(args) => ("docker stack config", args),
            Self::Rm(args) => ("docker stack rm", args),
            Self::Ps(args) => ("docker stack ps", args),
            Self::Services(args) => ("docker stack services", args),
            Self::Logs { args, .. } => ("docker service logs", args),
        };

        f.write_str(command)?;

        for arg in args {
            write!(f, " {arg}")?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn writes_each_command_on_the_app_s_files_and_its_stack() {
        let args = |line: &str| {
            StackCommand::parse(words(line))
                .expect("a command")
                .docker_args("web", "/c.yml", "/s.yml")
                .join(" ")
        };

        assert_eq!(
            args("deploy --prune"),
            "stack deploy -c /c.yml -c /s.yml --detach=false --prune web"
        );
        assert_eq!(args("config -q"), "stack config -c /c.yml -c /s.yml -q");
        assert_eq!(args("rm"), "stack rm web");
        assert_eq!(args("ps --no-trunc"), "stack ps --no-trunc web");
        assert_eq!(args("services"), "stack services web");
        assert_eq!(args("logs db -f"), "service logs -f web_db");
        assert_eq!(args("logs web_db"), "service logs web_db");
        assert_eq!(args("logs webapp_db"), "service logs web_webapp_db");
    }

    #[test]
    fn refuses_no_verb_an_unknown_one_and_logs_of_no_service() {
        assert!(matches!(
            StackCommand::parse(Vec::new()),
            Err(StackError::NoCommand { .. })
        ));
        assert!(matches!(
            StackCommand::parse(words("up")),
            Err(StackError::UnknownCommand { verb, .. }) if verb == "up"
        ));

        for line in ["logs", "logs -f"] {
            assert!(
                matches!(
                    StackCommand::parse(words(line)),
                    Err(StackError::MissingService)
                ),
                "{line}"
            );
        }
    }

    #[test]
    fn deploys_forwards_removes_in_reverse_and_reads_at_once() {
        assert_eq!(StackCommand::Deploy(Vec::new()).order(), Order::Forward);
        assert_eq!(StackCommand::Rm(Vec::new()).order(), Order::Reverse);
        assert_eq!(StackCommand::Ps(Vec::new()).order(), Order::Parallel);
    }

    #[test]
    fn says_the_command_with_its_arguments() {
        assert_eq!(
            StackCommand::parse(words("deploy --prune"))
                .expect("a command")
                .to_string(),
            "docker stack deploy --prune"
        );
        assert_eq!(
            StackCommand::parse(words("logs db -f"))
                .expect("a command")
                .to_string(),
            "docker service logs -f"
        );
    }
}
