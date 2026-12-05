//! GitHub's route, `github-releases`' service, on a fake GitHub.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use hangar_api::Changes as _;
use hangar_api::Services as _;
use hangar_api::{Follow, GithubData, GithubRead, GithubRelease, Shown, ShownCard};
use hangar_server::Settings;
use http::StatusCode;
use serde_json::json;

use std::time::Duration;

use super::{Calls, Down, Fixture, Server, card_changes, keeps_through_a_failed_reload};

/// A GitHub on port 0 with a release of `4thlabs/hangar` and one of `glanceapp/glance`, none of any other repository,
/// and a 500 for `4thlabs/broken`; it counts its calls; its URL.
async fn github(calls: Calls) -> String {
    github_down(calls, Down::default()).await
}

/// The GitHub of [`github`], which answers 500 to the calls of `4thlabs/hangar` once `down` is set; its URL.
async fn github_down(calls: Calls, down: Down) -> String {
    let router = axum::Router::new()
        .route("/repos/{owner}/{repo}/releases/latest", get(latest))
        .with_state((calls, down));

    quoll::test::spawn(router).await
}

async fn latest(
    State((calls, down)): State<(Calls, Down)>,
    Path((owner, repo)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    calls.count();

    let named = (owner.as_str(), repo.as_str());

    if named == ("4thlabs", "broken") || (named == ("4thlabs", "hangar") && down.fails()) {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }

    let refusal = |status: StatusCode, header: Option<(&'static str, &'static str)>| {
        let mut response = (status, Json(json!({ "message": "refused" }))).into_response();

        if let Some((name, value)) = header {
            response
                .headers_mut()
                .insert(name, value.parse().expect("a header's value"));
        }

        response
    };

    match named {
        ("4thlabs", "private") => {
            return refusal(StatusCode::FORBIDDEN, Some(("x-ratelimit-remaining", "59")));
        }
        ("4thlabs", "blocked") => return refusal(StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS, None),
        ("4thlabs", "secret") => return refusal(StatusCode::FORBIDDEN, None),
        ("4thlabs", "limited") => {
            return refusal(StatusCode::FORBIDDEN, Some(("x-ratelimit-remaining", "0")));
        }
        ("4thlabs", "waited") => {
            return refusal(StatusCode::FORBIDDEN, Some(("retry-after", "60")));
        }
        ("4thlabs", "throttled") => {
            return refusal(StatusCode::TOO_MANY_REQUESTS, Some(("retry-after", "60")));
        }
        _ => {}
    }

    assert_eq!(headers["accept"], "application/vnd.github+json");
    assert_eq!(headers["authorization"], "Bearer github-token");

    let (tag, published_at) = match (owner.as_str(), repo.as_str()) {
        ("4thlabs", "hangar") => ("v1.0.0", "2026-11-20T10:00:00Z"),
        ("glanceapp", "glance") => ("v0.9.0", "2026-11-25T10:00:00Z"),
        _ => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "message": "Not Found" })),
            )
                .into_response();
        }
    };

    Json(json!({
        "tag_name": tag,
        "html_url": format!("https://github.com/{owner}/{repo}/releases/tag/{tag}"),
        "published_at": published_at,
        "name": tag,
    }))
    .into_response()
}

fn release(repository: &str, tag: &str, published_at: &str) -> GithubRelease {
    GithubRelease {
        repository: repository.to_owned(),
        tag: tag.to_owned(),
        url: format!("https://github.com/{repository}/releases/tag/{tag}"),
        published_at: published_at.to_owned(),
    }
}

#[tokio::test]
async fn reads_the_latest_release_of_each_repository_in_its_order_and_leaves_one_without_out()
-> quoll::Result<()> {
    let calls = Calls::default();
    let url = github(calls.clone()).await;
    let fixture = Fixture::new(
        "  - { type: github-releases, column: 3, repositories: [4thlabs/hangar, 4thlabs/none, glanceapp/glance] }\n  \
         - { type: github-releases, column: 2, repositories: [glanceapp/glance] }\n",
    );
    let server = fixture
        .serve_with(
            &[("GITHUB_TOKEN", "github-token")],
            |settings: &mut Settings| {
                settings.github_api_url = url;
            },
        )
        .await;
    let placements = server.placements().await;

    assert_eq!(
        server
            .api()
            .services()
            .github(&placements[0].key, GithubRead { releases: false })
            .await?
            .value,
        GithubData { releases: None },
        "a part not asked is not read"
    );
    assert_eq!(calls.get(), 0, "GitHub is called for none");

    let read = GithubRead { releases: true };
    let first = server
        .api()
        .services()
        .github(&placements[0].key, read)
        .await?
        .value;
    let second = server
        .api()
        .services()
        .github(&placements[1].key, read)
        .await?
        .value;

    assert_eq!(
        first,
        GithubData {
            releases: Some(vec![
                release("4thlabs/hangar", "v1.0.0", "2026-11-20T10:00:00Z"),
                release("glanceapp/glance", "v0.9.0", "2026-11-25T10:00:00Z"),
            ]),
        }
    );
    assert_eq!(
        second,
        GithubData {
            releases: Some(vec![release(
                "glanceapp/glance",
                "v0.9.0",
                "2026-11-25T10:00:00Z"
            )]),
        }
    );
    assert_eq!(
        calls.get(),
        4,
        "each card asks its repositories: glance's release is asked by both"
    );

    server
        .api()
        .services()
        .github(&placements[0].key, read)
        .await?;

    assert_eq!(
        calls.get(),
        4,
        "a card read again within its ttl asks nothing, the repository with no release neither"
    );
    Ok(())
}

#[tokio::test]
async fn reads_a_card_once_within_its_ttl_and_calls_nothing_for_a_key_of_another_service() {
    let calls = Calls::default();
    let url = github(calls.clone()).await;
    let fixture = Fixture::new(
        "  - { type: github-releases, column: 3, repositories: [4thlabs/hangar] }\n  - { type: clock, column: 1 }\n",
    );
    let server = fixture
        .serve_with(
            &[("GITHUB_TOKEN", "github-token")],
            |settings: &mut Settings| {
                settings.github_api_url = url;
            },
        )
        .await;
    let placements = server.placements().await;
    let (github, clock) = (&placements[0].key, &placements[1].key);

    for _ in 0..2 {
        let (status, _, _) = server
            .get(&format!("/api/services/github/{github}?releases=true"))
            .await;

        assert_eq!(status, StatusCode::OK);
    }

    assert_eq!(calls.get(), 1, "the second read is served the card kept");

    for path in [
        format!("/api/services/finnhub/{github}?quotes=true"),
        format!("/api/services/github/{clock}?releases=true"),
        "/api/services/github/github-releases-1?releases=true".to_owned(),
    ] {
        assert_eq!(
            server.problem(&path).await,
            (
                StatusCode::NOT_FOUND,
                Some("widgets.unknown_placement".to_owned())
            ),
            "{path}"
        );
    }

    assert_eq!(calls.get(), 1, "a key of no GitHub widget calls nothing");
}

/// The server of `widgets`, its GitHub at `url`, with a token.
async fn serve(widgets: &str, url: String) -> (Fixture, Server) {
    let fixture = Fixture::new(widgets);
    let server = fixture
        .serve_with(
            &[("GITHUB_TOKEN", "github-token")],
            |settings: &mut Settings| {
                settings.github_api_url = url;
            },
        )
        .await;

    (fixture, server)
}

#[tokio::test]
async fn fails_a_card_whose_repository_fails_rather_than_leave_it_out() {
    let url = github(Calls::default()).await;
    let (_fixture, server) = serve(
        "  - { type: github-releases, column: 2, repositories: [4thlabs/hangar, 4thlabs/broken] }\n",
        url,
    )
    .await;
    let key = server.key("github-releases").await;

    assert_eq!(
        server
            .problem(&format!("/api/services/github/{key}?releases=true"))
            .await,
        (
            StatusCode::BAD_GATEWAY,
            Some("widgets.unavailable".to_owned())
        ),
        "a repository whose call fails is no repository with no release"
    );
}

#[tokio::test]
async fn keeps_a_card_whole_through_a_reload_that_fails() -> quoll::Result<()> {
    let down = Down::default();
    let url = github_down(Calls::default(), down.clone()).await;
    let (_fixture, server) = serve(
        "  - { type: github-releases, column: 3, ttl: 60, repositories: [4thlabs/hangar, glanceapp/glance] }\n",
        url,
    )
    .await;
    let key = server.key("github-releases").await;
    let read = GithubRead { releases: true };
    let card = server.api().services().github(&key, read).await?.value;

    keeps_through_a_failed_reload(&down, 1, Duration::from_secs(60), &card, || async {
        server
            .api()
            .services()
            .github(&key, read)
            .await
            .map(|card| card.value)
    })
    .await;
    Ok(())
}

#[tokio::test]
async fn leaves_out_a_repository_github_does_not_show_the_key() -> quoll::Result<()> {
    let url = github(Calls::default()).await;
    let (_fixture, server) = serve(
        "  - { type: github-releases, column: 3, repositories: [4thlabs/private, 4thlabs/hangar, 4thlabs/blocked] }\n",
        url,
    )
    .await;
    let key = server.key("github-releases").await;

    assert_eq!(
        server
            .api()
            .services()
            .github(&key, GithubRead { releases: true })
            .await?
            .value,
        GithubData {
            releases: Some(vec![release(
                "4thlabs/hangar",
                "v1.0.0",
                "2026-11-20T10:00:00Z"
            )]),
        },
        "a 403 that is no rate limit, and a 451"
    );
    Ok(())
}

#[tokio::test]
async fn fails_a_card_github_rate_limits_rather_than_leave_its_repositories_out() {
    let url = github(Calls::default()).await;

    for repository in ["4thlabs/limited", "4thlabs/waited", "4thlabs/throttled"] {
        let (_fixture, server) = serve(
            &format!(
                "  - {{ type: github-releases, column: 3, repositories: [4thlabs/hangar, {repository}] }}\n"
            ),
            url.clone(),
        )
        .await;
        let key = server.key("github-releases").await;

        assert_eq!(
            server
                .problem(&format!("/api/services/github/{key}?releases=true"))
                .await,
            (
                StatusCode::BAD_GATEWAY,
                Some("widgets.unavailable".to_owned())
            ),
            "{repository}"
        );
    }
}

#[tokio::test]
async fn fails_a_card_github_refuses_every_repository_of_rather_than_leave_them_all_out() {
    let url = github(Calls::default()).await;

    for repositories in ["[4thlabs/secret, 4thlabs/private]", "[4thlabs/blocked]"] {
        let (_fixture, server) = serve(
            &format!("  - {{ type: github-releases, column: 3, repositories: {repositories} }}\n"),
            url.clone(),
        )
        .await;
        let key = server.key("github-releases").await;

        assert_eq!(
            server
                .problem(&format!("/api/services/github/{key}?releases=true"))
                .await,
            (
                StatusCode::BAD_GATEWAY,
                Some("widgets.unavailable".to_owned())
            ),
            "a 403 of no rate limit's headers, or a 451, on every repository: {repositories}"
        );
    }
}

#[tokio::test]
async fn follows_the_card_its_route_reads() {
    let calls = Calls::default();
    let (_fixture, server) = serve(
        "  - { type: github-releases, column: 3, repositories: [4thlabs/hangar] }\n",
        github(calls.clone()).await,
    )
    .await;
    let key = server.key("github-releases").await;

    server
        .follows_the_card_its_route_reads(
            "github",
            &key,
            "releases=true",
            json!({ "releases": true }),
            || calls.get(),
        )
        .await;
}

#[tokio::test]
async fn follows_no_card_hangar_yml_does_not_place_or_places_as_a_widget_of_another_service() {
    let (_fixture, server) = serve(
        "  - { type: github-releases, column: 3, repositories: [4thlabs/hangar] }\n  - { type: clock, column: 1 }\n",
        github(Calls::default()).await,
    )
    .await;
    let placements = server.placements().await;
    let (github, clock) = (placements[0].key.clone(), placements[1].key.clone());

    server
        .api()
        .services()
        .github(&github, GithubRead { releases: true })
        .await
        .expect("read");

    let request: Follow = serde_json::from_value(json!({
        "cards": [
            { "service": "finnhub", "widget": github, "read": { "quotes": true } },
            { "service": "github", "widget": clock, "read": { "releases": true } },
            { "service": "github", "widget": "github-releases-1", "read": { "releases": true } },
            { "service": "github", "widget": github, "read": { "releases": true } },
        ],
    }))
    .expect("a body");
    let mut changes = server
        .api()
        .changes()
        .follow(&request)
        .await
        .expect("followed");
    let told = card_changes(&mut changes, Duration::from_secs(1)).await;

    assert_eq!(
        told.iter()
            .map(|change| (&change.shown, change.failing))
            .collect::<Vec<_>>(),
        [(
            &Shown::Card(ShownCard::Github {
                widget: github,
                read: GithubRead { releases: true },
            }),
            false
        )],
        "the card placed alone"
    );
}

#[tokio::test]
async fn tells_two_reads_of_one_widget_apart_each_at_the_version_of_its_read() {
    let (_fixture, server) = serve(
        "  - { type: github-releases, column: 3, repositories: [4thlabs/hangar] }\n",
        github(Calls::default()).await,
    )
    .await;
    let key = server.key("github-releases").await;
    let card = |releases| ShownCard::Github {
        widget: key.clone(),
        read: GithubRead { releases },
    };
    let mut read = Vec::new();

    for releases in [true, false] {
        let versioned = server
            .api()
            .services()
            .github(&key, GithubRead { releases })
            .await
            .expect("read");

        read.push(
            versioned
                .version(&Shown::Card(card(releases)))
                .map(str::to_owned),
        );
    }

    let request = Follow {
        cards: vec![card(true), card(false)],
        swarm: false,
    };
    let mut changes = server
        .api()
        .changes()
        .follow(&request)
        .await
        .expect("followed");
    let mut told = card_changes(&mut changes, Duration::from_secs(1)).await;

    told.sort_by_key(|change| change.shown != Shown::Card(card(true)));

    assert_ne!(read[0], read[1], "two cards, of two versions");
    assert_eq!(
        told.into_iter()
            .map(|change| (change.shown, change.version))
            .collect::<Vec<_>>(),
        [
            (Shown::Card(card(true)), read[0].clone()),
            (Shown::Card(card(false)), read[1].clone()),
        ],
        "each told under its own name, at the version of its read"
    );
}
