//! The swarm's calls, against a fake daemon served on port 0 that answers what the test tells it and records each
//! request: what each read asks for, and what each change sends, its body, its version and its query.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{Method, StatusCode, Uri, header::CONTENT_TYPE};
use axum::response::Response;
use futures::StreamExt;
use hangar_core::{
    Docker, JoinRequest, JoinRole, LabelChanges, NodeAction, NodeRefusal, StackPresence,
    SwarmError, SwarmLocalState, SwarmView,
};
use serde_json::{Value, json};

/// A request the fake daemon got.
#[derive(Debug, Clone)]
struct Request {
    method: Method,
    path: String,
    query: HashMap<String, String>,
    body: Option<Value>,
}

/// What the fake daemon answers a route.
#[derive(Debug, Clone)]
struct Answer {
    status: StatusCode,
    content_type: &'static str,
    body: Vec<u8>,
}

impl Answer {
    fn json(body: &Value) -> Self {
        Self::with_status(StatusCode::OK, body)
    }

    fn with_status(status: StatusCode, body: &Value) -> Self {
        Self {
            status,
            content_type: "application/json",
            body: body.to_string().into_bytes(),
        }
    }

    fn empty() -> Self {
        Self {
            status: StatusCode::OK,
            content_type: "text/plain",
            body: Vec::new(),
        }
    }
}

/// A daemon that answers each `METHOD /path` as the test says, a 404 otherwise, and records the requests.
#[derive(Debug, Default)]
struct FakeDaemon {
    answers: Mutex<HashMap<String, Answer>>,
    requests: Mutex<Vec<Request>>,
}

impl FakeDaemon {
    /// Serves the daemon on port 0, and a client of it.
    async fn serve() -> (Arc<Self>, Docker) {
        let daemon = Arc::new(Self::default());
        let router = axum::Router::new()
            .fallback(Self::answer)
            .with_state(Arc::clone(&daemon));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port");
        let address = listener.local_addr().expect("its address");

        tokio::spawn(async move { axum::serve(listener, router).await });

        let docker = Docker::with_host(&format!("tcp://{address}")).expect("a client");

        (daemon, docker)
    }

    /// Answers `route`, as `GET /nodes`, with `answer`.
    fn on(&self, route: &str, answer: Answer) -> &Self {
        self.answers
            .lock()
            .expect("no test panics with the lock")
            .insert(route.to_owned(), answer);
        self
    }

    /// The requests that were not reads.
    fn changes(&self) -> Vec<Request> {
        self.requests
            .lock()
            .expect("no test panics with the lock")
            .iter()
            .filter(|request| request.method != Method::GET)
            .cloned()
            .collect()
    }

    /// The query of the last request to `path`.
    fn query_of(&self, path: &str) -> HashMap<String, String> {
        self.requests
            .lock()
            .expect("no test panics with the lock")
            .iter()
            .rev()
            .find(|request| request.path == path)
            .map(|request| request.query.clone())
            .unwrap_or_else(|| panic!("no request to {path}"))
    }

    async fn answer(
        State(daemon): State<Arc<Self>>,
        method: Method,
        uri: Uri,
        body: Bytes,
    ) -> Response {
        let path = uri
            .path()
            .strip_prefix("/v1.44")
            .expect("the API's version")
            .to_owned();
        let query = uri
            .query()
            .map(|query| {
                url::form_urlencoded::parse(query.as_bytes())
                    .into_owned()
                    .collect::<HashMap<String, String>>()
            })
            .unwrap_or_default();
        let route = format!("{method} {path}");

        daemon
            .requests
            .lock()
            .expect("no test panics with the lock")
            .push(Request {
                method,
                path,
                query,
                body: serde_json::from_slice(&body).ok(),
            });

        let answer = daemon
            .answers
            .lock()
            .expect("no test panics with the lock")
            .get(&route)
            .cloned()
            .unwrap_or_else(|| {
                Answer::with_status(StatusCode::NOT_FOUND, &json!({ "message": route }))
            });

        Response::builder()
            .status(answer.status)
            .header(CONTENT_TYPE, answer.content_type)
            .body(Body::from(answer.body))
            .expect("a response")
    }
}

/// `GET /info` of a manager, `m1`, at `10.0.0.1`.
fn manager_info() -> Answer {
    Answer::json(&json!({
        "Swarm": {
            "LocalNodeState": "active",
            "ControlAvailable": true,
            "NodeID": "m1",
            "NodeAddr": "10.0.0.1",
            "RemoteManagers": [{ "NodeID": "m1", "Addr": "10.0.0.1:2377" }],
            "Cluster": { "ID": "c1" },
        },
    }))
}

/// `GET /nodes`: the leader `m1`, and a worker `w1` that is down, with a label, at version 7.
fn nodes() -> Answer {
    Answer::json(&json!([
        {
            "ID": "m1",
            "Version": { "Index": 3 },
            "Spec": { "Name": "", "Role": "manager", "Availability": "active", "Labels": {} },
            "Description": { "Hostname": "nas" },
            "Status": { "State": "ready" },
            "ManagerStatus": { "Leader": true, "Reachability": "reachable" },
        },
        {
            "ID": "w1",
            "Version": { "Index": 7 },
            "Spec": { "Name": "pi", "Role": "worker", "Availability": "active", "Labels": { "zone": "attic" } },
            "Description": { "Hostname": "pi" },
            "Status": { "State": "down" },
        },
    ]))
}

#[tokio::test]
async fn reads_the_cluster_on_a_manager_from_the_tasks_meant_to_run() {
    let (daemon, docker) = FakeDaemon::serve().await;

    daemon
        .on("GET /info", manager_info())
        .on("GET /nodes", nodes())
        .on(
            "GET /services",
            Answer::json(&json!([{
                "ID": "s1",
                "Spec": { "Name": "miniflux_db", "Labels": { "com.docker.stack.namespace": "miniflux" } },
                "ServiceStatus": { "RunningTasks": 1, "DesiredTasks": 1 },
            }])),
        )
        .on(
            "GET /tasks",
            Answer::json(&json!([
                { "ID": "t1", "ServiceID": "s1", "NodeID": "m1", "Slot": 1, "Status": { "State": "running" } },
                { "ID": "t2", "ServiceID": "gone", "NodeID": "m1", "Slot": 1, "Status": { "State": "running" } },
            ])),
        );

    let SwarmView::Manager(cluster) = docker.swarm().await.expect("the swarm") else {
        panic!("a manager's view");
    };

    assert_eq!(daemon.query_of("/services")["status"], "true");
    assert_eq!(
        daemon.query_of("/tasks")["filters"],
        r#"{"desired-state":["running"]}"#
    );
    assert_eq!(cluster.id, "c1");
    assert_eq!(cluster.nodes[0].hostname, "nas");
    assert_eq!(
        cluster.nodes[0].tasks, 1,
        "the task of a gone service counts nowhere"
    );
    assert_eq!(cluster.stacks[0].name, "miniflux");
}

#[tokio::test]
async fn makes_no_cluster_wide_call_on_a_worker() {
    let (daemon, docker) = FakeDaemon::serve().await;

    daemon.on(
        "GET /info",
        Answer::json(&json!({
            "Swarm": {
                "LocalNodeState": "active",
                "ControlAvailable": false,
                "RemoteManagers": [{ "NodeID": "m1", "Addr": "10.0.0.1:2377" }],
            },
        })),
    );

    assert_eq!(
        docker.swarm().await.expect("the swarm"),
        SwarmView::Worker {
            managers: vec!["10.0.0.1:2377".to_owned()]
        }
    );
    assert_eq!(
        daemon
            .requests
            .lock()
            .expect("no test panics with the lock")
            .len(),
        1
    );
}

#[tokio::test]
async fn tells_whether_a_stack_runs_from_the_services_of_its_label_alone() {
    let (daemon, docker) = FakeDaemon::serve().await;

    daemon.on("GET /info", manager_info()).on(
        "GET /services",
        Answer::json(&json!([{
            "ID": "s1",
            "Spec": { "Name": "miniflux_db", "Labels": { "com.docker.stack.namespace": "miniflux" } },
        }])),
    );

    assert_eq!(
        docker.stack_presence("miniflux").await.expect("asked"),
        StackPresence::Runs
    );
    assert_eq!(
        daemon.query_of("/services")["filters"],
        r#"{"label":["com.docker.stack.namespace=miniflux"]}"#
    );
    // A daemon that left the filter out: its answer is checked.
    assert_eq!(
        docker.stack_presence("alpha").await.expect("asked"),
        StackPresence::Absent
    );

    let paths: Vec<String> = daemon
        .requests
        .lock()
        .expect("no test panics with the lock")
        .iter()
        .map(|request| request.path.clone())
        .collect();

    assert!(
        paths
            .iter()
            .all(|path| path == "/info" || path == "/services"),
        "{paths:?}"
    );
}

#[tokio::test]
async fn runs_no_stack_it_could_remove_on_a_worker_and_asks_it_no_service() {
    let (daemon, docker) = FakeDaemon::serve().await;

    daemon.on(
        "GET /info",
        Answer::json(&json!({
            "Swarm": { "LocalNodeState": "active", "ControlAvailable": false },
        })),
    );

    assert_eq!(
        docker.stack_presence("miniflux").await.expect("asked"),
        StackPresence::Absent
    );
    assert_eq!(
        daemon
            .requests
            .lock()
            .expect("no test panics with the lock")
            .len(),
        1
    );
}

#[tokio::test]
async fn tells_no_stack_of_a_node_in_no_swarm_and_does_not_know_one_of_a_node_locked_pending_or_failed()
 {
    let (daemon, docker) = FakeDaemon::serve().await;

    for (state, presence) in [
        ("inactive", StackPresence::Absent),
        (
            "locked",
            StackPresence::Unknown {
                state: SwarmLocalState::Locked,
                error: String::new(),
            },
        ),
        (
            "pending",
            StackPresence::Unknown {
                state: SwarmLocalState::Pending,
                error: String::new(),
            },
        ),
        (
            "error",
            StackPresence::Unknown {
                state: SwarmLocalState::Error,
                error: "the swarm failed".to_owned(),
            },
        ),
    ] {
        let error = if state == "error" {
            "the swarm failed"
        } else {
            ""
        };

        daemon.on(
            "GET /info",
            Answer::json(&json!({ "Swarm": { "LocalNodeState": state, "Error": error } })),
        );

        assert_eq!(
            docker.stack_presence("miniflux").await.expect("asked"),
            presence,
            "{state}"
        );
    }

    let paths: Vec<String> = daemon
        .requests
        .lock()
        .expect("no test panics with the lock")
        .iter()
        .map(|request| request.path.clone())
        .collect();

    assert!(paths.iter().all(|path| path == "/info"), "{paths:?}");
}

#[tokio::test]
async fn promotes_a_node_by_sending_its_whole_spec_back_at_its_version() {
    let (daemon, docker) = FakeDaemon::serve().await;

    daemon
        .on("GET /nodes", nodes())
        .on("POST /nodes/w1/update", Answer::empty());

    docker
        .change_node("w1", NodeAction::Promote)
        .await
        .expect("the promotion");

    let [update] = daemon.changes().try_into().expect("one change");

    assert_eq!(update.query["version"], "7");
    assert_eq!(
        update.body,
        Some(
            json!({ "Name": "pi", "Role": "manager", "Availability": "active", "Labels": { "zone": "attic" } })
        )
    );
}

#[tokio::test]
async fn refuses_to_demote_the_last_manager_before_calling_the_daemon() {
    let (daemon, docker) = FakeDaemon::serve().await;

    daemon.on("GET /nodes", nodes());

    let refused = docker.change_node("m1", NodeAction::Demote).await;

    assert!(
        matches!(
            refused,
            Err(SwarmError::Refused {
                refusal: NodeRefusal::LastManager,
                ..
            })
        ),
        "{refused:?}"
    );
    assert!(matches!(
        docker.change_node("gone", NodeAction::Drain).await,
        Err(SwarmError::UnknownNode { node }) if node == "gone"
    ));
    assert!(daemon.changes().is_empty());
}

#[tokio::test]
async fn removes_a_worker_that_is_down_and_relabels_it_over_its_labels_of_now() {
    let (daemon, docker) = FakeDaemon::serve().await;

    daemon
        .on("GET /nodes", nodes())
        .on("DELETE /nodes/w1", Answer::empty())
        .on("POST /nodes/w1/update", Answer::empty());

    docker
        .change_node("w1", NodeAction::Remove)
        .await
        .expect("the removal");
    docker
        .change_node_labels(
            "w1",
            &LabelChanges {
                set: [("gpu".to_owned(), "nvidia".to_owned())].into(),
                remove: ["absent".to_owned()].into(),
            },
        )
        .await
        .expect("the labels");

    let [removal, relabel] = daemon.changes().try_into().expect("two changes");

    assert_eq!(removal.method, Method::DELETE);
    assert_eq!(removal.path, "/nodes/w1");
    assert_eq!(
        relabel.body.expect("a spec")["Labels"],
        json!({ "gpu": "nvidia", "zone": "attic" })
    );
}

#[tokio::test]
async fn gives_the_daemon_s_own_words_when_it_refuses_a_change() {
    let (daemon, docker) = FakeDaemon::serve().await;
    let message = "can't find manager in raft memberlist";

    daemon.on("GET /nodes", nodes()).on(
        "POST /nodes/w1/update",
        Answer::with_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            &json!({ "message": message }),
        ),
    );

    let rejected = docker.change_node("w1", NodeAction::Drain).await;

    assert!(
        matches!(&rejected, Err(SwarmError::Rejected { status: 500, message: said, .. }) if said == message),
        "{rejected:?}"
    );
}

#[tokio::test]
async fn tells_a_node_that_is_not_a_manager_from_a_daemon_out_of_reach() {
    let (daemon, docker) = FakeDaemon::serve().await;
    let message = "This node is not a swarm manager. Worker nodes can't be used to view or modify cluster state.";

    daemon.on(
        "GET /services",
        Answer::with_status(
            StatusCode::SERVICE_UNAVAILABLE,
            &json!({ "message": message }),
        ),
    );

    let refused = docker.stack_tasks("miniflux").await;
    let unreachable = Docker::with_host("tcp://127.0.0.1:1")
        .expect("a client")
        .stack_tasks("miniflux")
        .await;

    assert!(
        matches!(&refused, Err(SwarmError::Rejected { status: 503, message: said, .. }) if said == message),
        "{refused:?}"
    );
    assert!(
        matches!(&unreachable, Err(SwarmError::Docker(_))),
        "{unreachable:?}"
    );
}

#[tokio::test]
async fn creates_and_joins_a_swarm_listening_on_the_managers_port() {
    let (daemon, docker) = FakeDaemon::serve().await;

    daemon
        .on("POST /swarm/init", Answer::json(&json!("m1")))
        .on("POST /swarm/join", Answer::empty());

    docker
        .init_swarm(Some("192.168.1.10"))
        .await
        .expect("the swarm");
    docker
        .join_swarm(&JoinRequest {
            manager_address: "10.0.0.1:2377".to_owned(),
            token: "SWMTKN-1-secret".to_owned(),
            advertise_address: None,
        })
        .await
        .expect("the join");

    let [init, join] = daemon.changes().try_into().expect("two changes");

    assert_eq!(
        init.body,
        Some(json!({ "ListenAddr": "0.0.0.0:2377", "AdvertiseAddr": "192.168.1.10" }))
    );
    assert_eq!(
        join.body,
        Some(json!({
            "ListenAddr": "0.0.0.0:2377",
            "RemoteAddrs": ["10.0.0.1:2377"],
            "JoinToken": "SWMTKN-1-secret",
        }))
    );
}

#[tokio::test]
async fn gives_the_join_commands_of_this_manager_and_rotates_a_token_with_the_spec_unchanged() {
    let (daemon, docker) = FakeDaemon::serve().await;
    let spec = json!({ "Name": "default", "Orchestration": { "TaskHistoryRetentionLimit": 5 } });

    daemon
        .on("GET /info", manager_info())
        .on(
            "GET /swarm",
            Answer::json(&json!({
                "Version": { "Index": 12 },
                "Spec": spec,
                "JoinTokens": { "Worker": "SWMTKN-worker", "Manager": "SWMTKN-manager" },
            })),
        )
        .on("POST /swarm/update", Answer::empty());

    let commands = docker.join_commands().await.expect("the commands");

    docker
        .rotate_join_token(JoinRole::Manager)
        .await
        .expect("the rotation");

    let [update] = daemon.changes().try_into().expect("one change");

    assert_eq!(
        commands.worker,
        "docker swarm join --token SWMTKN-worker 10.0.0.1:2377"
    );
    assert_eq!(
        commands.manager,
        "docker swarm join --token SWMTKN-manager 10.0.0.1:2377"
    );
    assert_eq!(update.query["version"], "12");
    assert_eq!(update.query["rotateManagerToken"], "true");
    assert_eq!(update.query["rotateWorkerToken"], "false");
    assert_eq!(update.body, Some(spec));
}

#[tokio::test]
async fn lists_the_tasks_of_a_stack_s_services_alone() {
    let (daemon, docker) = FakeDaemon::serve().await;

    daemon
        .on("GET /nodes", nodes())
        .on(
            "GET /services",
            Answer::json(&json!([
                { "ID": "s1", "Spec": { "Name": "miniflux_db", "Labels": { "com.docker.stack.namespace": "miniflux" } } },
                { "ID": "s2", "Spec": { "Name": "whoami" } },
            ])),
        )
        .on(
            "GET /tasks",
            Answer::json(&json!([
                { "ID": "t1", "ServiceID": "s1", "NodeID": "w1", "Slot": 1, "Status": { "State": "failed" } },
            ])),
        );

    let tasks = docker.stack_tasks("miniflux").await.expect("the tasks");

    assert_eq!(
        daemon.query_of("/tasks")["filters"],
        r#"{"service":["s1"]}"#
    );
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].name, "miniflux_db.1");
    assert_eq!(tasks[0].node, "pi");
    assert!(
        docker
            .stack_tasks("absent")
            .await
            .expect("no tasks")
            .is_empty()
    );
}

#[tokio::test]
async fn follows_a_service_s_logs_each_line_labelled_with_its_task_and_node() {
    let (daemon, docker) = FakeDaemon::serve().await;
    let lines = "2026-11-28T10:00:00.000Z com.docker.swarm.node.id=w1,com.docker.swarm.task.id=t1 ready\n\
                 2026-11-28T10:00:01.000Z com.docker.swarm.task.id=t9876543210abcdef started\n";

    daemon
        .on("GET /nodes", nodes())
        .on(
            "GET /services",
            Answer::json(&json!([
                { "ID": "s1", "Spec": { "Name": "miniflux_db", "Labels": { "com.docker.stack.namespace": "miniflux" } } },
            ])),
        )
        .on(
            "GET /tasks",
            Answer::json(&json!([{ "ID": "t1", "ServiceID": "s1", "NodeID": "w1", "Slot": 1 }])),
        )
        .on(
            "GET /services/s1/logs",
            Answer {
                status: StatusCode::OK,
                content_type: "application/vnd.docker.raw-stream",
                body: lines.as_bytes().to_vec(),
            },
        );

    let logs = docker
        .service_logs("miniflux", "miniflux_db", None)
        .await
        .expect("the logs");
    let read: Vec<String> = logs.map(|line| line.expect("a line")).collect().await;
    let query = daemon.query_of("/services/s1/logs");

    assert_eq!(
        read,
        [
            "2026-11-28T10:00:00.000Z miniflux_db.1@pi | ready",
            "2026-11-28T10:00:01.000Z t9876543210a | started"
        ]
    );
    assert_eq!(
        (
            query["follow"].as_str(),
            query["details"].as_str(),
            query["tail"].as_str()
        ),
        ("true", "true", "200")
    );
    assert!(matches!(
        docker.service_logs("whoami", "miniflux_db", None).await,
        Err(SwarmError::UnknownService { .. })
    ));
}
