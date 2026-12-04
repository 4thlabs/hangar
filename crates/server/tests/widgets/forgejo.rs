//! Forgejo's route, `forgejo-ci`'s service, on a fake Forgejo.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::Json;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use hangar_api::Services as _;
use hangar_api::{ForgejoData, ForgejoRead, ForgejoRepository, ForgejoRun};
use http::StatusCode;
use serde_json::{Value, json};

use std::time::Duration;

use super::{Down, Fixture, advance, keeps_through_a_failed_reload};

/// The repositories the fake was asked the runs of, and the pages of `mo` and `pat` it was asked, in no order.
#[derive(Debug, Clone, Default)]
struct Asked(Arc<Mutex<Vec<String>>>);

impl Asked {
    fn sorted(&self) -> Vec<String> {
        let mut asked = self.0.lock().expect("no test panics with the lock").clone();

        asked.sort();

        asked
    }
}

/// A repository as Forgejo lists it.
fn repository(
    full_name: &str,
    updated_at: &str,
    archived: bool,
    has_actions: bool,
    empty: bool,
) -> Value {
    json!({
        "full_name": full_name,
        "html_url": format!("https://forgejo.example.com/{full_name}"),
        "updated_at": updated_at,
        "archived": archived,
        "empty": empty,
        "has_actions": has_actions,
        "stars_count": 3,
    })
}

/// A Forgejo on port 0, which answers its token alone, as a bearer. `ana` owns four repositories: one that runs
/// Actions, one archived, one without Actions and one empty; `ben` is none it has, a 404; `dan` owns one whose runs
/// fail, a 500; `eve`'s repositories fail, a 500; `fay` owns one that runs nothing now; `gil` is withheld from the key,
/// a 403, and `hal`, a 451; `ivy` owns two whose runs are withheld, a 403 and a 451; `jo` and `kim` own a full first
/// page, whose second answers 404 and 403; `lu` owns 45, which a Forgejo capped at 30 a page gives in two pages; `mo`
/// owns one, its first page answered for every page asked, as by a proxy that drops `page`; `pat` owns one more on
/// each page, a list that never ends; `ned` owns one Forgejo
/// names with no owner, `solo`. A page past the last is empty. The search finds a fifth, of `cleo`, whose runs
/// Forgejo does not have, a 404. Its URL.
async fn forgejo(asked: Asked) -> String {
    forgejo_down(asked, Down::default()).await
}

/// The Forgejo of [`forgejo`], whose list of `ana`'s repositories answers 500 once `down` is set: an outage of part
/// of the card. Its URL.
async fn forgejo_down(asked: Asked, down: Down) -> String {
    forgejo_faults(asked, down, Down::default()).await
}

/// The Forgejo of [`forgejo_down`], whose lists of `ana`'s and `fay`'s repositories answer 403 once `refused` is set:
/// a token Forgejo refuses every owner to. Its URL.
async fn forgejo_faults(asked: Asked, down: Down, refused: Down) -> String {
    let router = axum::Router::new()
        .route("/api/v1/repos/search", get(search))
        .route("/api/v1/users/{owner}/repos", get(owned))
        .route("/api/v1/repos/{owner}/{name}/actions/runs", get(runs))
        .with_state((asked, down, refused));

    quoll::test::spawn(router).await
}

fn refused(headers: &HeaderMap) -> bool {
    headers
        .get("authorization")
        .is_none_or(|key| key != "Bearer forgejo-token")
}

fn ana() -> Vec<Value> {
    vec![
        repository(
            "ana/hangar",
            "2026-11-25T10:00:00+01:00",
            false,
            true,
            false,
        ),
        repository("ana/old", "2026-11-26T10:00:00Z", true, true, false),
        repository("ana/notes", "2026-11-20T10:00:00Z", false, false, false),
        repository("ana/empty", "2026-11-01T10:00:00Z", false, true, true),
    ]
}

async fn search(headers: HeaderMap, Query(query): Query<HashMap<String, String>>) -> Response {
    if refused(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    assert_eq!(query["limit"], "50");

    if query["page"] != "1" {
        return Json(json!({ "ok": true, "data": [] })).into_response();
    }

    let mut found = ana();

    found.push(repository(
        "cleo/site",
        "2026-11-24T10:00:00Z",
        false,
        true,
        false,
    ));

    Json(json!({ "ok": true, "data": found })).into_response()
}

async fn owned(
    State((asked, down, withheld)): State<(Asked, Down, Down)>,
    Path(owner): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    if refused(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    if owner == "lu" {
        assert_eq!(query["limit"], "50");

        // Capped at 30 a page, as Forgejo's `MAX_RESPONSE_ITEMS` may: 30, then 15, then none.
        let page: usize = query["page"].parse().expect("a page");
        let found: Vec<Value> = (0..45)
            .skip((page - 1) * 30)
            .take(30)
            .map(|n| {
                repository(
                    &format!("lu/r{n}"),
                    "2026-10-01T10:00:00Z",
                    false,
                    false,
                    false,
                )
            })
            .collect();

        return Json(found).into_response();
    }

    if matches!(owner.as_str(), "mo" | "pat") {
        asked
            .0
            .lock()
            .expect("no test panics with the lock")
            .push(format!("{owner} page {}", query["page"]));
    }

    if owner == "pat" {
        return Json(vec![repository(
            &format!("pat/r{}", query["page"]),
            "2026-10-01T10:00:00Z",
            false,
            false,
            false,
        )])
        .into_response();
    }

    if owner == "mo" {
        return Json(vec![repository(
            "mo/again",
            "2026-10-01T10:00:00Z",
            false,
            false,
            false,
        )])
        .into_response();
    }

    if matches!(owner.as_str(), "jo" | "kim") {
        return match query["page"].as_str() {
            "1" => Json(
                (0..50)
                    .map(|n| {
                        repository(
                            &format!("{owner}/r{n}"),
                            "2026-10-01T10:00:00Z",
                            false,
                            false,
                            false,
                        )
                    })
                    .collect::<Vec<_>>(),
            )
            .into_response(),
            _ if owner == "jo" => StatusCode::NOT_FOUND.into_response(),
            _ => StatusCode::FORBIDDEN.into_response(),
        };
    }

    if matches!(owner.as_str(), "ana" | "fay") && withheld.fails() {
        return StatusCode::FORBIDDEN.into_response();
    }

    // Past the last page, an owner Forgejo lists has no more.
    if query["page"] != "1" && matches!(owner.as_str(), "ana" | "dan" | "fay" | "ivy" | "ned") {
        return Json(Vec::<Value>::new()).into_response();
    }

    match owner.as_str() {
        "ana" if down.fails() => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        "ana" => Json(ana()).into_response(),
        "dan" => Json(vec![repository(
            "dan/broken",
            "2026-11-21T10:00:00Z",
            false,
            true,
            false,
        )])
        .into_response(),
        "fay" => Json(vec![repository(
            "fay/app",
            "2026-11-22T10:00:00Z",
            false,
            true,
            false,
        )])
        .into_response(),
        "ned" => Json(vec![repository(
            "solo",
            "2026-11-23T10:00:00Z",
            false,
            true,
            false,
        )])
        .into_response(),
        "eve" => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        "gil" => StatusCode::FORBIDDEN.into_response(),
        "hal" => StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS.into_response(),
        "ivy" => Json(vec![
            repository("ivy/private", "2026-10-01T10:00:00Z", false, true, false),
            repository("ivy/blocked", "2026-10-02T10:00:00Z", false, true, false),
        ])
        .into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn runs(
    State((asked, _, _)): State<(Asked, Down, Down)>,
    Path((owner, name)): Path<(String, String)>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    if refused(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    asked
        .0
        .lock()
        .expect("no test panics with the lock")
        .push(format!("{owner}/{name}"));

    assert_eq!(
        query.as_deref(),
        Some("status=running&status=waiting&status=blocked&limit=50&page=1")
    );

    match (owner.as_str(), name.as_str()) {
        ("ana", "hangar") => {}
        ("dan", "broken") => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        ("ivy", "private") => return StatusCode::FORBIDDEN.into_response(),
        ("ivy", "blocked") => return StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS.into_response(),
        ("fay", "app") => {
            return Json(json!({ "total_count": 0, "workflow_runs": [] })).into_response();
        }
        _ => return StatusCode::NOT_FOUND.into_response(),
    }

    let run = |id: u64, status: &str, created: &str, started: &str| {
        json!({
            "id": id,
            "title": format!("Run {id}"),
            "status": status,
            "workflow_id": "ci.yml",
            "prettyref": "main",
            "html_url": format!("https://forgejo.example.com/ana/hangar/actions/runs/{id}"),
            "created": created,
            "started": started,
            "stopped": "0001-01-01T00:00:00Z",
            "repository": { "full_name": "ana/hangar" },
        })
    };

    Json(json!({
        "total_count": 3,
        "workflow_runs": [
            run(1, "waiting", "2026-11-26T09:00:00Z", "0001-01-01T00:00:00Z"),
            run(2, "running", "2026-11-26T08:00:00Z", "2026-11-26T08:40:00Z"),
            run(3, "running", "2026-11-26T08:30:00Z", "2026-11-26T08:31:00Z"),
        ],
    }))
    .into_response()
}

/// Both parts.
const BOTH: ForgejoRead = ForgejoRead {
    repositories: true,
    runs: true,
};

/// What `read` gives of the Forgejo of `url`, for `owners` if given.
async fn ci(url: &str, owners: Option<&str>, read: ForgejoRead) -> quoll::Result<ForgejoData> {
    let owners = owners.map_or_else(String::new, |owners| format!(", owners: {owners}"));
    let fixture = Fixture::new(&format!(
        "  - {{ type: forgejo-ci, column: 2, url: '{url}'{owners} }}\n"
    ));

    fixture.env("FORGEJO_API_KEY=forgejo-token\n");

    let server = fixture.serve().await;
    let key = server.key("forgejo-ci").await;

    server
        .api()
        .services()
        .forgejo(&key, read)
        .await
        .map(|card| card.value)
}

/// The runs of `ana/hangar` that have not finished, as Forgejo lists them.
fn active_runs() -> Vec<ForgejoRun> {
    let run = |id: u64, status: &str, created: &str, started: Option<&str>| ForgejoRun {
        id,
        repository: "ana/hangar".to_owned(),
        title: format!("Run {id}"),
        status: status.to_owned(),
        reference: "main".to_owned(),
        url: format!("https://forgejo.example.com/ana/hangar/actions/runs/{id}"),
        created_at: created.to_owned(),
        started_at: started.map(str::to_owned),
    };

    vec![
        run(1, "waiting", "2026-11-26T09:00:00.000Z", None),
        run(
            2,
            "running",
            "2026-11-26T08:00:00.000Z",
            Some("2026-11-26T08:40:00.000Z"),
        ),
        run(
            3,
            "running",
            "2026-11-26T08:30:00.000Z",
            Some("2026-11-26T08:31:00.000Z"),
        ),
    ]
}

fn listed(full_name: &str, updated_at: &str, archived: bool) -> ForgejoRepository {
    ForgejoRepository {
        full_name: full_name.to_owned(),
        url: format!("https://forgejo.example.com/{full_name}"),
        updated_at: updated_at.to_owned(),
        archived,
    }
}

/// `ana`'s repositories, as Forgejo lists them.
fn anas() -> Vec<ForgejoRepository> {
    vec![
        listed("ana/hangar", "2026-11-25T09:00:00.000Z", false),
        listed("ana/old", "2026-11-26T10:00:00.000Z", true),
        listed("ana/notes", "2026-11-20T10:00:00.000Z", false),
        listed("ana/empty", "2026-11-01T10:00:00.000Z", false),
    ]
}

#[tokio::test]
async fn reads_the_runs_of_the_repositories_of_its_owners_that_run_actions_and_skips_an_owner_it_cannot_see()
-> quoll::Result<()> {
    let asked = Asked::default();
    let url = forgejo(asked.clone()).await;

    let data = ci(&url, Some("[ana, ben]"), BOTH).await?;

    assert_eq!(
        data,
        ForgejoData {
            repositories: Some(anas()),
            runs: Some(active_runs()),
        }
    );
    assert_eq!(
        asked.sorted(),
        ["ana/hangar"],
        "neither the archived, the empty, nor the one without Actions"
    );
    Ok(())
}

#[tokio::test]
async fn reads_every_repository_the_key_sees_and_leaves_out_the_runs_forgejo_does_not_have()
-> quoll::Result<()> {
    let asked = Asked::default();
    let url = forgejo(asked.clone()).await;

    let data = ci(&url, None, BOTH).await?;
    let mut every = anas();

    every.push(listed("cleo/site", "2026-11-24T10:00:00.000Z", false));

    assert_eq!(
        data,
        ForgejoData {
            repositories: Some(every),
            runs: Some(active_runs()),
        }
    );
    assert_eq!(asked.sorted(), ["ana/hangar", "cleo/site"]);
    Ok(())
}

#[tokio::test]
async fn reads_the_repositories_alone_without_their_runs_and_the_runs_alone() -> quoll::Result<()> {
    let asked = Asked::default();
    let url = forgejo(asked.clone()).await;
    let repositories = ForgejoRead {
        repositories: true,
        runs: false,
    };
    let runs = ForgejoRead {
        repositories: false,
        runs: true,
    };

    assert_eq!(
        ci(&url, Some("[ana]"), repositories).await?,
        ForgejoData {
            repositories: Some(anas()),
            runs: None,
        }
    );
    assert!(asked.sorted().is_empty(), "no run asked");
    assert_eq!(
        ci(&url, Some("[ana]"), runs).await?,
        ForgejoData {
            repositories: None,
            runs: Some(active_runs()),
        }
    );
    Ok(())
}

#[tokio::test]
async fn loads_a_card_of_no_repository_when_forgejo_has_none_of_its_owners() -> quoll::Result<()> {
    let url = forgejo(Asked::default()).await;

    assert_eq!(
        ci(&url, Some("[ben]"), BOTH).await?,
        ForgejoData {
            repositories: Some(vec![]),
            runs: Some(vec![]),
        }
    );
    Ok(())
}

#[tokio::test]
async fn fails_a_card_whose_owner_or_runs_fail_rather_than_leave_them_out() {
    let url = forgejo(Asked::default()).await;

    for owners in ["[ana, eve]", "[ana, dan]"] {
        let error = ci(&url, Some(owners), BOTH)
            .await
            .expect_err("a call that fails is no owner or run Forgejo does not have");

        assert_eq!(error.status(), Some(StatusCode::BAD_GATEWAY), "{owners}");
    }
}

#[tokio::test]
async fn reads_every_page_of_an_owner_from_a_forgejo_that_caps_its_pages() -> quoll::Result<()> {
    let url = forgejo(Asked::default()).await;
    let data = ci(
        &url,
        Some("[lu]"),
        ForgejoRead {
            repositories: true,
            runs: false,
        },
    )
    .await?;

    assert_eq!(
        data.repositories.expect("the repositories").len(),
        45,
        "a page of 30 is not the last: an empty one is"
    );
    Ok(())
}

#[tokio::test]
async fn fails_a_card_whose_list_of_repositories_never_ends_rather_than_read_on() {
    let asked = Asked::default();
    let url = forgejo(asked.clone()).await;
    let read = ForgejoRead {
        repositories: true,
        runs: false,
    };
    let error = tokio::time::timeout(Duration::from_secs(30), ci(&url, Some("[pat]"), read))
        .await
        .expect("the load ends")
        .expect_err("past its pages, the list is cut");

    assert_eq!(error.status(), Some(StatusCode::BAD_GATEWAY));
    assert_eq!(asked.sorted().len(), 1000, "a page more is asked of none");
}

#[tokio::test]
async fn fails_a_card_whose_forgejo_answers_the_same_page_again_at_its_second_page() {
    let asked = Asked::default();
    let url = forgejo(asked.clone()).await;
    let read = ForgejoRead {
        repositories: true,
        runs: false,
    };
    let error = ci(&url, Some("[mo]"), read)
        .await
        .expect_err("the list cannot be read whole");

    assert_eq!(error.status(), Some(StatusCode::BAD_GATEWAY));
    assert_eq!(asked.sorted(), ["mo page 1", "mo page 2"]);
}

#[tokio::test]
async fn leaves_out_the_runs_of_a_repository_forgejo_names_with_no_owner() -> quoll::Result<()> {
    let asked = Asked::default();
    let url = forgejo(asked.clone()).await;
    let data = ci(&url, Some("[ana, ned]"), BOTH).await?;

    assert_eq!(data.runs, Some(active_runs()));
    assert_eq!(asked.sorted(), ["ana/hangar"], "no runs asked of solo");
    Ok(())
}

#[tokio::test]
async fn fails_a_card_whose_owner_goes_missing_past_its_first_page_rather_than_cut_its_list() {
    let url = forgejo(Asked::default()).await;

    for owners in ["[ana, jo]", "[ana, kim]"] {
        let error = ci(&url, Some(owners), BOTH).await.expect_err(
            "only the first page says the owner is missing: past it, the list would be cut",
        );

        assert_eq!(error.status(), Some(StatusCode::BAD_GATEWAY), "{owners}");
    }
}

/// What the server logs on the thread of a test that captures it: a buffer the test reads.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

thread_local! {
    /// The buffer of this thread's test, when it captures what is logged.
    static CAPTURED: std::cell::RefCell<Option<Captured>> = const { std::cell::RefCell::new(None) };
}

/// The writer of the one subscriber of the tests: into the buffer of the thread that logs, if its test captures, else
/// nowhere. One global subscriber rather than one per thread, whose interest tracing caches across threads.
struct OnThisThread;

impl std::io::Write for OnThisThread {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        CAPTURED.with(|captured| {
            if let Some(Captured(log)) = &*captured.borrow() {
                log.lock()
                    .expect("one writer at a time")
                    .extend_from_slice(bytes);
            }
        });
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Captured {
    /// What is logged on this thread from now on, the test's runtime running every task of the server on it.
    fn start() -> Self {
        static SUBSCRIBER: std::sync::Once = std::sync::Once::new();

        SUBSCRIBER.call_once(|| {
            tracing::subscriber::set_global_default(
                tracing_subscriber::fmt()
                    .with_writer(|| OnThisThread)
                    .with_ansi(false)
                    .finish(),
            )
            .expect("the one subscriber of the tests");
        });

        let log = Self::default();

        CAPTURED.with(|captured| *captured.borrow_mut() = Some(log.clone()));
        log
    }

    /// How many warnings name Forgejo so far.
    fn warnings(&self) -> usize {
        let written = self.0.lock().expect("written").clone();

        String::from_utf8(written)
            .expect("UTF-8")
            .lines()
            .filter(|line| line.contains(" WARN ") && line.contains("Forgejo"))
            .count()
    }

    /// Once `count` warnings name Forgejo, within 5 s.
    async fn warned(&self, count: usize) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);

        while self.warnings() < count {
            assert!(
                tokio::time::Instant::now() < deadline,
                "{count} warnings within 5 s"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

#[tokio::test]
async fn logs_each_failed_load_of_a_card_once_whether_a_reader_waited_for_it_or_not()
-> quoll::Result<()> {
    let log = Captured::start();
    let down = Down::default();
    let url = forgejo_down(Asked::default(), down.clone()).await;
    let fixture = Fixture::new(&format!(
        "  - {{ type: forgejo-ci, column: 2, url: '{url}', ttl: 60, owners: [ana, fay] }}\n  - {{ type: forgejo-ci, \
         column: 2, url: '{url}', owners: [eve] }}\n"
    ));

    fixture.env("FORGEJO_API_KEY=forgejo-token\n");

    let server = fixture.serve().await;
    let services = server.api().services();
    // In the order of `hangar.yml`: the card of `ana` and `fay`, then that of `eve`, whose repositories fail.
    let keys: Vec<String> = server
        .placements()
        .await
        .into_iter()
        .map(|placement| placement.key)
        .collect();
    let card = services.forgejo(&keys[0], BOTH).await?.value;

    // A reload behind the stale card, which no reader waits for.
    down.set();
    advance(Duration::from_secs(61)).await;
    assert_eq!(
        services.forgejo(&keys[0], BOTH).await?.value,
        card,
        "served stale"
    );
    tokio::time::timeout(Duration::from_secs(5), down.failed(1))
        .await
        .expect("the reload calls Forgejo");
    // The load and quoll-cache log in one poll of its worker, with no await between them: both are in once one is.
    log.warned(1).await;

    // A first load that fails, which two readers wait for.
    let (first, second) = tokio::join!(
        services.forgejo(&keys[1], BOTH),
        services.forgejo(&keys[1], BOTH)
    );

    assert!(first.is_err() && second.is_err(), "no card kept");

    // A reader logs before it answers: every log of both cases is in.
    assert_eq!(log.warnings(), 2, "one log per failure");
    Ok(())
}

#[tokio::test]
async fn keeps_a_card_whole_through_a_reload_that_fails() -> quoll::Result<()> {
    let down = Down::default();
    let url = forgejo_down(Asked::default(), down.clone()).await;
    let fixture = Fixture::new(&format!(
        "  - {{ type: forgejo-ci, column: 2, url: '{url}', ttl: 60, owners: [ana, fay] }}\n"
    ));

    fixture.env("FORGEJO_API_KEY=forgejo-token\n");

    let server = fixture.serve().await;
    let key = server.key("forgejo-ci").await;
    let card = server.api().services().forgejo(&key, BOTH).await?.value;

    keeps_through_a_failed_reload(&down, 1, Duration::from_secs(60), &card, || async {
        server
            .api()
            .services()
            .forgejo(&key, BOTH)
            .await
            .map(|card| card.value)
    })
    .await;
    Ok(())
}

#[tokio::test]
async fn reads_each_card_s_runs_in_its_own_load() -> quoll::Result<()> {
    let asked = Asked::default();
    let url = forgejo(asked.clone()).await;
    // ben has no repository Forgejo shows: both declarations ask the runs of ana's alone, each in its load.
    let fixture = Fixture::new(&format!(
        "  - {{ type: forgejo-ci, column: 2, url: '{url}', owners: [ana] }}\n  - {{ type: forgejo-ci, column: 3, \
         url: '{url}', owners: [ana, ben] }}\n"
    ));

    fixture.env("FORGEJO_API_KEY=forgejo-token\n");

    let server = fixture.serve().await;

    for placement in server.placements().await {
        let data = server
            .api()
            .services()
            .forgejo(&placement.key, BOTH)
            .await?
            .value;

        assert_eq!(data.runs, Some(active_runs()));
    }

    assert_eq!(
        asked.sorted(),
        ["ana/hangar", "ana/hangar"],
        "each card asks the runs of its repositories, none shared"
    );
    Ok(())
}

#[tokio::test]
async fn leaves_out_an_owner_or_runs_forgejo_withholds_from_the_key() -> quoll::Result<()> {
    let asked = Asked::default();
    let url = forgejo(asked.clone()).await;
    let data = ci(&url, Some("[ana, gil, hal, ivy]"), BOTH).await?;
    let names: Vec<_> = data
        .repositories
        .expect("asked")
        .into_iter()
        .map(|repository| repository.full_name)
        .collect();

    assert_eq!(
        data.runs,
        Some(active_runs()),
        "ivy's runs, a 403 and a 451, left out"
    );
    assert!(
        !names
            .iter()
            .any(|name| name.starts_with("gil/") || name.starts_with("hal/")),
        "{names:?}"
    );
    assert_eq!(
        asked.sorted(),
        ["ana/hangar", "ivy/blocked", "ivy/private"],
        "the runs of every repository of the owners it shows"
    );
    Ok(())
}

#[tokio::test]
async fn fails_a_card_whose_every_owner_or_every_runs_forgejo_withholds_rather_than_load_it_empty()
{
    let url = forgejo(Asked::default()).await;

    for owners in ["[gil, hal]", "[ivy]"] {
        let error = ci(&url, Some(owners), BOTH)
            .await
            .expect_err("a refusal of every item is the key's, not a fact of the data");

        assert_eq!(error.status(), Some(StatusCode::BAD_GATEWAY), "{owners}");
    }
}

#[tokio::test]
async fn keeps_a_card_whole_through_a_reload_whose_every_owner_is_refused() -> quoll::Result<()> {
    let refused = Down::default();
    let url = forgejo_faults(Asked::default(), Down::default(), refused.clone()).await;
    let fixture = Fixture::new(&format!(
        "  - {{ type: forgejo-ci, column: 2, url: '{url}', ttl: 60, owners: [ana, fay] }}\n"
    ));

    fixture.env("FORGEJO_API_KEY=forgejo-token\n");

    let server = fixture.serve().await;
    let key = server.key("forgejo-ci").await;
    let card = server.api().services().forgejo(&key, BOTH).await?.value;

    keeps_through_a_failed_reload(&refused, 2, Duration::from_secs(60), &card, || async {
        server
            .api()
            .services()
            .forgejo(&key, BOTH)
            .await
            .map(|card| card.value)
    })
    .await;
    Ok(())
}

#[tokio::test]
async fn follows_the_card_its_route_reads() {
    let asked = Asked::default();
    let url = forgejo(asked.clone()).await;
    let fixture = Fixture::new(&format!(
        "  - {{ type: forgejo-ci, column: 2, url: '{url}', owners: [ana] }}\n"
    ));

    fixture.env("FORGEJO_API_KEY=forgejo-token\n");

    let server = fixture.serve().await;
    let key = server.key("forgejo-ci").await;

    server
        .follows_the_card_its_route_reads(
            "forgejo",
            &key,
            "repositories=true&runs=true",
            json!({ "repositories": true, "runs": true }),
            || asked.0.lock().expect("no test panics with the lock").len(),
        )
        .await;
}
