//! The family of the followed reads made of several values, each read beside what the follow stream told last of each
//! kind it lists, through the states of their parts: each part failing with a value kept or none, or never loading, and
//! each kind of node. The stream is the server's (`App::changes`), the reads its routes', on a fake daemon.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures::StreamExt;
use hangar_api::{Change, Follow, Shown, Versioned};
use serde_json::{Value, json};

use super::Told;
use crate::{App, Settings};

/// The kind of node the fake daemon is.
#[derive(Clone, Copy, Debug)]
enum Node {
    Outside,
    Worker,
    Manager,
}

/// How the fake daemon answers a list.
#[derive(Clone, Copy, Debug)]
enum Answer {
    Up,
    Down,
    /// It never answers, as a daemon that hangs.
    Hangs,
}

/// What the fake daemon answers: how it lists its containers and its images, and the node it is.
struct Daemon {
    containers: Answer,
    images: Answer,
    node: Node,
}

type Shared = Arc<Mutex<Daemon>>;

/// How long a state takes at most to be told whole: a step's changes are awaited until the reads equal them, within it.
const TOLD_WITHIN: Duration = Duration::from_secs(30);

/// How long a read or a change that waits for no part that hangs takes at most.
const AT_ONCE: Duration = Duration::from_secs(5);

/// The list entry of `alpha`'s container.
fn alpha() -> Value {
    json!([{
        "Id": "a".repeat(64),
        "Names": ["/alpha-web-1"],
        "Image": "nginx:alpine",
        "ImageID": "sha256:nginx",
        "State": "running",
        "Status": "Up 2 minutes",
        "Labels": {
            "com.docker.compose.project": "alpha",
            "com.docker.compose.service": "web",
            "com.docker.compose.container-number": "1",
        },
    }])
}

/// What `daemon` says to `/info` of the node it is.
fn info(node: Node) -> Value {
    match node {
        Node::Outside => json!({ "Swarm": { "LocalNodeState": "inactive" } }),
        Node::Worker => json!({ "Swarm": {
            "LocalNodeState": "active",
            "ControlAvailable": false,
            "RemoteManagers": [{ "NodeID": "m1", "Addr": "10.0.0.1:2377" }],
        } }),
        Node::Manager => json!({ "Swarm": {
            "LocalNodeState": "active",
            "ControlAvailable": true,
            "NodeID": "m1",
            "Cluster": { "ID": "c1" },
        } }),
    }
}

/// What the daemon answers, as `answer` says, with `body` when it is up.
async fn answered(answer: Answer, body: Value) -> Response {
    match answer {
        Answer::Up => Json(body).into_response(),
        Answer::Down => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        Answer::Hangs => futures::future::pending().await,
    }
}

/// A server of the data directory `dir` on a fake daemon that answers as `daemon` says.
async fn app(dir: &tempfile::TempDir, daemon: &Shared) -> App {
    let router = axum::Router::new()
        .route("/v1.44/events", get(futures::future::pending::<()>))
        .route(
            "/v1.44/containers/json",
            get(|State(daemon): State<Shared>| async move {
                let answer = daemon
                    .lock()
                    .expect("no test panics with the lock")
                    .containers;

                answered(answer, alpha()).await
            }),
        )
        .route(
            "/v1.44/containers/{id}/json",
            get(|| async { Json(json!({ "RestartCount": 0 })) }),
        )
        .route(
            "/v1.44/images/json",
            get(|State(daemon): State<Shared>| async move {
                let answer = daemon.lock().expect("no test panics with the lock").images;
                let images = json!([{
                    "Id": "sha256:nginx",
                    "RepoTags": ["nginx:alpine"],
                    "RepoDigests": ["nginx@sha256:old"],
                }]);

                answered(answer, images).await
            }),
        )
        .route(
            "/v1.44/info",
            get(|State(daemon): State<Shared>| async move {
                Json(info(
                    daemon.lock().expect("no test panics with the lock").node,
                ))
            }),
        )
        .route("/v1.44/nodes", get(|| async { Json(json!([])) }))
        .route("/v1.44/services", get(|| async { Json(json!([])) }))
        .route("/v1.44/tasks", get(|| async { Json(json!([])) }))
        .with_state(Arc::clone(daemon));
    let url = quoll::test::spawn(router).await;
    let docker =
        hangar_core::Docker::with_host(&url.replace("http://", "tcp://")).expect("a client");
    let data = dir.path().to_str().expect("UTF-8").to_owned();
    let settings = Settings::read(|name| match name {
        "HANGAR_DATA_DIR" => Some(data.clone()),
        "HANGAR_STORE_URL" => Some("https://example.com/store.git".to_owned()),
        "DOMAIN" => Some("example.com".to_owned()),
        "HANGAR_URL" => Some("https://hangar.example.com".to_owned()),
        "HANGAR_SECRET" => Some("0123456789abcdef0123456789abcdef".to_owned()),
        _ => None,
    })
    .expect("the settings are valid");

    App::new(&settings, docker).await
}

/// A cloned store in `dir`: `alpha` installed and ready for a swarm, with `hangar_yml`.
fn store(dir: &tempfile::TempDir, hangar_yml: &str) {
    let store = dir.path().join("app-store");
    let alpha = store.join("store/alpha");
    let compose = "services:\n  web:\n    image: nginx:alpine\n";

    std::fs::create_dir_all(store.join(".git")).expect("created");
    std::fs::create_dir_all(store.join("config")).expect("created");
    std::fs::create_dir_all(&alpha).expect("created");
    std::fs::write(alpha.join("compose.yml"), compose).expect("written");
    std::fs::write(alpha.join("compose.swarm.yml"), compose).expect("written");
    std::fs::write(store.join("config/hangar.yml"), hangar_yml).expect("written");
    std::fs::create_dir_all(dir.path().join("app-installed")).expect("created");
    std::os::unix::fs::symlink(&alpha, dir.path().join("app-installed/alpha")).expect("linked");
}

/// A whole `hangar.yml`, which files `alpha`.
const WHOLE: &str = "categories:\n  - { name: Media, color: blue, stacks: [alpha] }\n";

/// The version of `shown` that `read` lists, or the status it failed with.
fn listed<T>(read: &quoll::Result<Versioned<T>>, shown: &Shown) -> Result<Option<String>, String> {
    match read {
        Ok(read) => Ok(read.version(shown).map(str::to_owned)),
        Err(error) => Err(format!("{:?}", error.status())),
    }
}

/// One server, its follow stream and what the stream told last of each kind.
struct Followed {
    app: App,
    told: Told,
    last: Vec<Change>,
}

impl Followed {
    /// A server on `daemon` with the data directory `dir`, followed as `/` and `/cluster` follow it.
    async fn new(dir: &tempfile::TempDir, daemon: &Shared) -> Self {
        let app = app(dir, daemon).await;
        let told = app
            .changes(Follow {
                cards: Vec::new(),
                swarm: true,
            })
            .await;

        Self {
            app,
            told,
            last: Vec::new(),
        }
    }

    /// Keeps `change` as the last told of its kind.
    fn keep(&mut self, change: Change) {
        self.last.retain(|kept| kept.shown != change.shown);
        self.last.push(change);
    }

    /// The next change of `shown` the stream tells, within [`AT_ONCE`], the others kept on the way.
    async fn next_of(&mut self, shown: &Shown) -> Change {
        let deadline = tokio::time::Instant::now() + AT_ONCE;

        loop {
            let change = tokio::time::timeout_at(deadline, self.told.next())
                .await
                .unwrap_or_else(|_| panic!("{shown:?} told within {AT_ONCE:?}"))
                .expect("the stream goes on");

            self.keep(change.clone());

            if &change.shown == shown {
                return change;
            }
        }
    }

    /// Reads `/docker/apps` and `/docker/swarm`, and awaits what the stream tells until each row's read and change
    /// are equal; then adds to `differ` each row of `state` that still differs after [`TOLD_WITHIN`].
    async fn check(&mut self, state: &str, differ: &mut Vec<String>) {
        let deadline = tokio::time::Instant::now() + TOLD_WITHIN;

        loop {
            let rows = self.differ(state).await;

            if rows.is_empty() {
                return;
            }

            match tokio::time::timeout_at(deadline, self.told.next()).await {
                Ok(Some(change)) => self.keep(change),
                _ => {
                    differ.extend(rows);

                    return;
                }
            }
        }
    }

    /// The rows of `state` whose read and last change differ. A read that fails is compared with nothing on a kind
    /// whose part serves: the images of a read of the apps that fails on the containers or the apps.
    async fn differ(&self, state: &str) -> Vec<String> {
        let mut differ = Vec::new();
        let projects = self.app.docker.projects().await;
        let swarm = self.app.swarm.view().await;
        let rows = [
            (
                "Containers, /docker/apps",
                Shown::Containers,
                listed(&projects, &Shown::Containers),
                true,
            ),
            (
                "Images, /docker/apps",
                Shown::Images,
                listed(&projects, &Shown::Images),
                false,
            ),
            (
                "Swarm, /docker/swarm",
                Shown::Swarm,
                listed(&swarm, &Shown::Swarm),
                true,
            ),
        ];

        for (row, shown, read, fails_with_its_read) in rows {
            let told = self.last.iter().find(|change| change.shown == shown);
            let (failing, version) = told.map_or((None, None), |change| {
                (Some(change.failing), change.version.clone())
            });
            let equal = match &read {
                Err(_) => !fails_with_its_read || (failing == Some(true) && version.is_none()),
                Ok(Some(read)) => failing == Some(false) && version.as_ref() == Some(read),
                Ok(None) => version.is_none(),
            };

            if !equal {
                differ.push(format!(
                    "{state} | {row} | told failing {failing:?} {version:?} | read {read:?}"
                ));
            }
        }

        differ
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn tells_each_joined_read_at_the_version_of_the_next_read_through_the_states_of_its_parts() {
    let mut differ = Vec::new();

    // One server through the states of its parts.
    {
        let dir = tempfile::tempdir().expect("a temporary directory");

        store(&dir, WHOLE);

        let daemon = Arc::new(Mutex::new(Daemon {
            containers: Answer::Up,
            images: Answer::Down,
            node: Node::Outside,
        }));
        let set = |change: &dyn Fn(&mut Daemon)| {
            change(&mut daemon.lock().expect("no test panics with the lock"));
        };
        let mut followed = Followed::new(&dir, &daemon).await;
        let docker = Arc::clone(&followed.app.docker);

        followed
            .check("a outside, images never read, no check", &mut differ)
            .await;

        docker.keep_registry_digests(
            [("nginx:alpine".to_owned(), "sha256:new".to_owned())]
                .into_iter()
                .collect(),
        );
        followed
            .check("b outside, images never read, a check", &mut differ)
            .await;

        set(&|daemon| daemon.images = Answer::Up);
        docker.reload_images().await;
        followed.check("c images read", &mut differ).await;

        set(&|daemon| daemon.images = Answer::Down);
        docker.reload_images().await;
        followed.check("d images kept, failing", &mut differ).await;

        set(&|daemon| daemon.containers = Answer::Down);
        docker.settle().await;
        followed
            .check("e containers kept, failing", &mut differ)
            .await;

        set(&|daemon| {
            daemon.containers = Answer::Up;
            daemon.node = Node::Worker;
        });
        docker.settle().await;
        docker.settle_swarm().await;
        followed.check("f worker", &mut differ).await;

        set(&|daemon| daemon.node = Node::Manager);
        docker.settle_swarm().await;
        followed.check("g manager", &mut differ).await;
    }

    // A server whose containers never load: none kept.
    {
        let dir = tempfile::tempdir().expect("a temporary directory");

        store(&dir, WHOLE);

        let daemon = Arc::new(Mutex::new(Daemon {
            containers: Answer::Down,
            images: Answer::Up,
            node: Node::Manager,
        }));
        let mut followed = Followed::new(&dir, &daemon).await;

        followed
            .check("h manager, containers never read", &mut differ)
            .await;
    }

    // A server whose store's apps never read: an invalid hangar.yml, before any whole one.
    for node in [Node::Outside, Node::Worker, Node::Manager] {
        let dir = tempfile::tempdir().expect("a temporary directory");

        store(&dir, "categories: [");

        let daemon = Arc::new(Mutex::new(Daemon {
            containers: Answer::Up,
            images: Answer::Up,
            node,
        }));
        let mut followed = Followed::new(&dir, &daemon).await;

        followed
            .check(&format!("i {node:?}, the apps never read"), &mut differ)
            .await;
    }

    assert!(differ.is_empty(), "{differ:#?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_and_tells_each_joined_read_at_once_while_a_part_it_is_not_made_of_hangs() {
    // The containers hang before any is served: the swarm, which is not made of them, is read and told at once.
    {
        let dir = tempfile::tempdir().expect("a temporary directory");

        store(&dir, WHOLE);

        let daemon = Arc::new(Mutex::new(Daemon {
            containers: Answer::Hangs,
            images: Answer::Up,
            node: Node::Outside,
        }));
        let mut followed = Followed::new(&dir, &daemon).await;
        let swarm = tokio::time::timeout(AT_ONCE, followed.app.swarm.view())
            .await
            .expect("the swarm read waits for no containers")
            .expect("the swarm served");
        let told = followed.next_of(&Shown::Swarm).await;

        assert_eq!(told.version.as_deref(), swarm.version(&Shown::Swarm));
        assert_eq!(
            swarm.version(&Shown::Containers),
            None,
            "its own version alone"
        );
    }

    // The images hang before the first image check: the read of the apps does without them, and their first state is
    // told at once.
    {
        let dir = tempfile::tempdir().expect("a temporary directory");

        store(&dir, WHOLE);

        let daemon = Arc::new(Mutex::new(Daemon {
            containers: Answer::Up,
            images: Answer::Hangs,
            node: Node::Outside,
        }));
        let mut followed = Followed::new(&dir, &daemon).await;
        let projects = tokio::time::timeout(AT_ONCE, followed.app.docker.projects())
            .await
            .expect("the read of the apps waits for no images")
            .expect("the apps served");
        let told = followed.next_of(&Shown::Images).await;

        assert!(!told.failing);
        assert_eq!(told.version.as_deref(), projects.version(&Shown::Images));
    }
}
