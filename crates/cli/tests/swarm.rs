//! `hangar swarm`, as a shell runs it: against a fake `docker` first in the `PATH`, a script that logs each call and the
//! value of `DOMAIN` it was given.

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

use tempfile::TempDir;

/// The fake `docker`: it logs its arguments, one call per line, then `DOMAIN` and `TRAEFIK_HOST` as it got them, and
/// fails with code 3 when its last argument is the one `HANGAR_TEST_FAIL` names.
const FAKE_DOCKER: &str = r#"#!/bin/sh
echo "$*" >> "$HANGAR_TEST_LOG"
echo "DOMAIN=$DOMAIN TRAEFIK_HOST=${TRAEFIK_HOST-unset}" >> "$HANGAR_TEST_LOG.env"
for last in "$@"; do :; done
if [ "$last" = "${HANGAR_TEST_FAIL:-none}" ]; then echo "nothing found in stack: $last" >&2; exit 3; fi
echo "$last done"
"#;

/// The categories: `traefik` and `jellyfin` can run in the swarm, `gluetun` cannot.
const CONFIG: &str = "
categories:
  - { name: Network, color: blue, stacks: [traefik, gluetun] }
  - { name: Media, color: purple, stacks: [jellyfin] }
";

/// A data directory with the apps of [`CONFIG`] installed and a `.env.global`, the fake `docker`, and the log of its
/// calls.
struct Fixture {
    dir: TempDir,
    data: PathBuf,
    bin: PathBuf,
    log: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("a temporary directory can be made");
        let data = dir.path().join("data");
        let bin = dir.path().join("bin");
        let log = dir.path().join("docker.log");
        let config = data.join("app-store/config");

        fs::create_dir_all(&config).expect("the config folder can be made");
        fs::write(config.join("hangar.yml"), CONFIG).expect("hangar.yml can be written");
        fs::write(data.join(".env.global"), "DOMAIN=example.com\n").expect(".env.global");

        for (app, swarm) in [("traefik", true), ("gluetun", false), ("jellyfin", true)] {
            let folder = data.join("app-installed").join(app);

            fs::create_dir_all(&folder).expect("the app's folder can be made");
            fs::write(
                folder.join("compose.yml"),
                "services:\n  web:\n    labels: [\"host=${TRAEFIK_HOST}\"]\n",
            )
            .expect("the compose file can be written");

            if swarm {
                fs::write(folder.join("compose.swarm.yml"), "services: {}\n")
                    .expect("the swarm file can be written");
            }
        }

        fs::create_dir_all(&bin).expect("the bin folder can be made");
        fs::write(bin.join("docker"), FAKE_DOCKER).expect("the fake docker can be written");
        fs::set_permissions(bin.join("docker"), fs::Permissions::from_mode(0o755))
            .expect("the fake docker can be made executable");

        Self {
            dir,
            data,
            bin,
            log,
        }
    }

    /// `hangar` with `args`, in the fixture's folder, its data directory set.
    fn hangar(&self, args: &[&str]) -> Command {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![self.bin.clone()];

        paths.extend(std::env::split_paths(&path));

        let mut command = Command::new(env!("CARGO_BIN_EXE_hangar"));

        command
            .args(args)
            .current_dir(self.dir.path())
            .env("HANGAR_DATA_DIR", &self.data)
            .env_remove("HANGAR_STORE_URL")
            .env_remove("DOMAIN")
            .env("PATH", std::env::join_paths(paths).expect("the PATH joins"))
            .env("HANGAR_TEST_LOG", &self.log);
        command
    }

    /// The calls of the fake `docker`, in order.
    fn calls(&self) -> Vec<String> {
        Self::lines(&self.log)
    }

    /// The variables each call got, in order.
    fn environments(&self) -> Vec<String> {
        Self::lines(&self.log.with_extension("log.env"))
    }

    fn lines(path: &PathBuf) -> Vec<String> {
        fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The files of `app`, as `docker stack deploy` and `config` take them.
    fn files(&self, app: &str) -> String {
        let folder = self.data.join("app-installed").join(app);

        format!(
            "-c {} -c {}",
            folder.join("compose.yml").display(),
            folder.join("compose.swarm.yml").display()
        )
    }
}

fn run(command: &mut Command) -> Output {
    command
        .output()
        .expect("the binary was built for this test")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn deploys_every_swarm_app_in_order_with_env_global_in_its_environment_seeded_first() {
    let fixture = Fixture::new();

    let output = run(&mut fixture.hangar(&["swarm", "deploy"]));

    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        fixture.calls(),
        [
            format!(
                "stack deploy {} --detach=false traefik",
                fixture.files("traefik")
            ),
            format!(
                "stack deploy {} --detach=false jellyfin",
                fixture.files("jellyfin")
            ),
        ]
    );
    assert_eq!(
        fixture.environments()[0],
        "DOMAIN=example.com TRAEFIK_HOST="
    );
    assert!(
        fs::read_to_string(fixture.data.join(".env.global"))
            .expect(".env.global")
            .contains("TRAEFIK_HOST=")
    );
}

#[test]
fn removes_a_category_s_swarm_apps_in_reverse_and_lists_the_stacks() {
    let fixture = Fixture::new();

    let removed = run(&mut fixture.hangar(&["swarm", "Network", "rm"]));
    let every = run(&mut fixture.hangar(&["swarm", "rm"]));
    let listed = run(&mut fixture.hangar(&["swarm", "ls", "--format", "json"]));

    assert!(removed.status.success(), "{}", stderr(&removed));
    assert!(every.status.success(), "{}", stderr(&every));
    assert!(listed.status.success(), "{}", stderr(&listed));
    assert_eq!(
        fixture.calls(),
        [
            "stack rm traefik",
            "stack rm jellyfin",
            "stack rm traefik",
            "stack ls --format json"
        ]
    );
}

#[test]
fn follows_the_logs_of_a_service_of_one_app() {
    let fixture = Fixture::new();

    let output = run(&mut fixture.hangar(&["swarm", "jellyfin", "logs", "jellyfin_web", "-f"]));

    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(fixture.calls(), ["service logs -f jellyfin_web"]);
}

#[test]
fn refuses_an_app_named_directly_that_cannot_run_in_the_swarm() {
    let fixture = Fixture::new();

    let output = run(&mut fixture.hangar(&["swarm", "gluetun", "ps"]));

    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("gluetun is not a swarm app"),
        "{}",
        stderr(&output)
    );
    assert!(fixture.calls().is_empty());
}

#[test]
fn stops_at_the_first_failure_and_exits_with_its_code() {
    let fixture = Fixture::new();

    let output = run(fixture
        .hangar(&["swarm", "deploy"])
        .env("HANGAR_TEST_FAIL", "traefik"));

    assert_eq!(output.status.code(), Some(3), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("docker stack deploy failed on traefik, exit 3"),
        "{}",
        stderr(&output)
    );
    assert_eq!(fixture.calls().len(), 1);
}

#[test]
fn says_which_commands_there_are_for_an_unknown_one() {
    let fixture = Fixture::new();

    let output = run(&mut fixture.hangar(&["swarm", "traefik", "up"]));

    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output)
            .contains("unknown swarm command `up`: deploy, config, rm, ps, services or logs"),
        "{}",
        stderr(&output)
    );
}
