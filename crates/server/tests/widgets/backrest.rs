//! Backrest's route, `backrest-summary`'s service, on a fake Backrest.

use axum::Json;
use axum::routing::post;
use hangar_api::Services as _;
use hangar_api::{BackrestData, BackrestHealth, BackrestRead, BackrestRepository};
use http::StatusCode;
use serde_json::{Value, json};

use super::{Calls, Fixture, Server, counted};

/// A Backrest on port 0, whose summary has a repository that ran well, one that failed, and one that never ran.
async fn backrest() -> String {
    backrest_counted(&Calls::default()).await
}

/// The Backrest of [`backrest`], which counts every call it answers in `calls`; its URL.
async fn backrest_counted(calls: &Calls) -> String {
    let router = axum::Router::new().route(
        "/v1.Backrest/GetSummaryDashboard",
        post(|Json(request): Json<Value>| async move {
            assert_eq!(request, json!({}));

            Json(json!({
                "repoSummaries": [
                    {
                        "id": "nas",
                        "backupsSuccessLast30days": "30",
                        "bytesAddedLast30days": "1048576",
                        "protectedBytes": "5000000000",
                        "nextBackupTimeMs": "1700003600000",
                        "recentBackups": {
                            "status": ["STATUS_SUCCESS", "STATUS_ERROR"],
                            "timestampMs": ["1700000000000", "1699900000000"],
                            "bytesAdded": ["1024", "0"],
                        },
                    },
                    { "id": "cloud", "recentBackups": { "status": ["STATUS_ERROR"], "timestampMs": [1_700_000_000_000_u64] } },
                    { "id": "new" },
                ],
                "planSummaries": [],
            }))
        }),
    );

    quoll::test::spawn(counted(router, calls)).await
}

/// The server of a store that places a card of the Backrest at `url`.
async fn serve(url: &str) -> (Fixture, Server) {
    let fixture = Fixture::new(&format!(
        "  - {{ type: backrest-summary, column: 2, url: '{url}' }}\n"
    ));
    let server = fixture.serve().await;

    (fixture, server)
}

#[tokio::test]
async fn reads_each_repository_and_its_last_backup() -> quoll::Result<()> {
    let url = backrest().await;
    let fixture = Fixture::new(&format!(
        "  - {{ type: backrest-summary, column: 2, url: '{url}' }}\n"
    ));
    let server = fixture.serve().await;
    let key = server.key("backrest-summary").await;

    let data = server
        .api()
        .services()
        .backrest(&key, BackrestRead { repositories: true })
        .await?
        .value;

    assert_eq!(
        data,
        BackrestData {
            repositories: Some(vec![
                BackrestRepository {
                    id: "nas".to_owned(),
                    status: Some("SUCCESS".to_owned()),
                    health: BackrestHealth::Healthy,
                    last_run_at: Some("2023-11-14T22:13:20.000Z".to_owned()),
                    successes: 30,
                    bytes_added: 1_048_576,
                    protected_bytes: 5_000_000_000,
                    next_backup_at: Some("2023-11-14T23:13:20.000Z".to_owned()),
                },
                BackrestRepository {
                    id: "cloud".to_owned(),
                    status: Some("ERROR".to_owned()),
                    health: BackrestHealth::Failed,
                    last_run_at: Some("2023-11-14T22:13:20.000Z".to_owned()),
                    successes: 0,
                    bytes_added: 0,
                    protected_bytes: 0,
                    next_backup_at: None,
                },
                BackrestRepository {
                    id: "new".to_owned(),
                    status: None,
                    health: BackrestHealth::NeverRun,
                    last_run_at: None,
                    successes: 0,
                    bytes_added: 0,
                    protected_bytes: 0,
                    next_backup_at: None,
                },
            ]),
        }
    );
    assert_eq!(
        server
            .api()
            .services()
            .backrest(
                &key,
                BackrestRead {
                    repositories: false
                }
            )
            .await?
            .value,
        BackrestData { repositories: None },
        "a part not asked is not read"
    );
    Ok(())
}

#[tokio::test]
async fn reads_a_card_in_one_load_of_one_call_kept_for_its_ttl() -> quoll::Result<()> {
    let calls = Calls::default();
    let url = backrest_counted(&calls).await;
    let (_fixture, server) = serve(&url).await;
    let key = server.key("backrest-summary").await;

    for _ in 0..2 {
        server
            .api()
            .services()
            .backrest(&key, BackrestRead { repositories: true })
            .await?;
    }

    assert_eq!(calls.get(), 1, "the summary, once within the ttl");
    Ok(())
}

#[tokio::test]
async fn fails_a_card_whose_backrest_does_not_answer() {
    let (_fixture, server) = serve(super::NOTHING).await;
    let key = server.key("backrest-summary").await;

    assert_eq!(
        server
            .problem(&format!("/api/services/backrest/{key}?repositories=true"))
            .await,
        (
            StatusCode::BAD_GATEWAY,
            Some("widgets.unavailable".to_owned())
        )
    );
}

#[tokio::test]
async fn follows_the_card_its_route_reads() {
    let calls = Calls::default();
    let (_fixture, server) = serve(&backrest_counted(&calls).await).await;
    let key = server.key("backrest-summary").await;

    server
        .follows_the_card_its_route_reads(
            "backrest",
            &key,
            "repositories=true",
            json!({ "repositories": true }),
            || calls.get(),
        )
        .await;
}
