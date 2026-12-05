//! GitHub's public API: the latest release of each repository of a widget, read together in a card's load. GitHub
//! gives 60 calls an hour without a token: a card's calls are made again once its `ttl` passes, 30 minutes by default,
//! and a longer one asks less often. Two cards that name one repository each ask it. A repository GitHub has no release of, or
//! withholds from the key, is left out; GitHub's rate limit, and any other failure, fails the card.

use std::fmt;

use futures::future::OptionFuture;
use hangar_api::{GithubData, GithubRead, GithubRelease};
use http::StatusCode;
use http::header::RETRY_AFTER;
use quoll::client;
use serde::Deserialize;

use super::card::Card;
use super::error::{Found, LoadError, Missing, gathered};
use super::fan_out::FanOut;
use super::{Declared, Service};

/// The version of GitHub's REST API the contract follows.
const VERSION: &str = "2022-11-28";

quoll::api! {
    /// GitHub's REST API. Its token, when there is one, goes in `Authorization: Bearer ...`.
    #[server(none)]
    #[header("Accept" = "application/vnd.github+json")]
    #[header("X-GitHub-Api-Version" = VERSION)]
    #[error(GithubMessage)]
    pub(super) api GithubApi = "";

    #[auth(Bearer)]
    pub(super) group Releases {
        GET "/repos/{owner}/{repo}/releases/latest" => latest(owner: &str, repo: &str) -> Release;
    }
}

/// What GitHub answers on an error.
#[derive(Debug, Deserialize)]
pub(super) struct GithubMessage {
    message: String,
}

impl fmt::Display for GithubMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// A release, with the fields the card reads.
#[derive(Debug, Deserialize)]
pub(super) struct Release {
    tag_name: String,
    html_url: String,
    published_at: String,
}

/// GitHub, as the widgets read it.
pub(super) struct Github;

impl Card for Github {
    type Read = GithubRead;
    type Data = GithubData;
    type Client = GithubApiClient;
    /// The repositories, `owner/repo`.
    type Options<'a> = &'a [String];

    const NAME: &'static str = "GitHub";

    fn shown(widget: String, read: Self::Read) -> hangar_api::ShownCard {
        hangar_api::ShownCard::Github { widget, read }
    }

    fn options<'a>(found: Declared<'a>) -> Option<&'a [String]> {
        match found {
            Declared::Github { repositories, .. } => Some(repositories),
            _ => None,
        }
    }

    /// The client of GitHub at the address of `service`, with its token when there is one.
    fn client(service: &Service) -> Result<GithubApiClient, LoadError> {
        service.client::<GithubApi>("GitHub", service.key().map(client::bearer))
    }

    /// The parts `read` asks of GitHub, for `repositories`, read with one client.
    async fn load<'a>(
        client: &GithubApiClient,
        repositories: Self::Options<'a>,
        read: GithubRead,
    ) -> Result<GithubData, LoadError> {
        let GithubRead { releases } = read;
        let releases =
            OptionFuture::from(releases.then(|| Self::releases(client, repositories))).await;

        Ok(GithubData {
            releases: releases.transpose()?,
        })
    }
}

impl Github {
    /// The latest release of each of `repositories`, in their order, a few asked at once. A repository GitHub shows no
    /// release of, or withholds from the key, or a name that is not one, is left out: a fact of the data. Every one
    /// withheld, GitHub's rate limit and any other failure fail the card, which keeps its last value, so that an outage
    /// or a limit never replaces it with one that lacks repositories.
    async fn releases(
        client: &GithubApiClient,
        repositories: &[String],
    ) -> Result<Vec<GithubRelease>, LoadError> {
        let releases = FanOut::new()
            .each(
                repositories
                    .iter()
                    .map(|repository| Self::latest(client, repository)),
            )
            .await?;

        gathered(releases, || {
            format!(
                "read the latest release of any of the repositories on GitHub: {}",
                repositories.join(", ")
            )
        })
    }

    /// Whether `error` is GitHub's rate limit: a 429, or a 403 that says so in its headers, no call left
    /// (`x-ratelimit-remaining: 0`) or a wait (`retry-after`). It fails the card, where a 403 of one repository alone
    /// is a repository GitHub does not show the key, left out.
    fn is_rate_limited<E>(error: &quoll::Error<E>) -> bool {
        let headers = error.headers();

        match error.status() {
            Some(StatusCode::TOO_MANY_REQUESTS) => true,
            Some(StatusCode::FORBIDDEN) => {
                headers.contains_key(RETRY_AFTER)
                    || headers
                        .get("x-ratelimit-remaining")
                        .is_some_and(|remaining| remaining == "0")
            }
            _ => false,
        }
    }

    /// The latest release of `repository`, `owner/repo`, or why it is missing, which is logged: GitHub shows none, as
    /// for a repository with no release, renamed or private, or the name is not a repository's.
    async fn latest(
        client: &GithubApiClient,
        repository: &str,
    ) -> Result<Result<GithubRelease, Missing>, LoadError> {
        let Some((owner, repo)) = repository.split_once('/') else {
            tracing::warn!(
                repository,
                "leaving a name that is not a repository, owner/repo, out of GitHub's releases"
            );

            return Ok(Err(Missing::Absent));
        };
        let release = match client.releases().latest(owner, repo).await {
            Err(error) if Self::is_rate_limited(&error) => Err(error),
            answer => answer.item(),
        }
        .map_err(LoadError::call(format!(
            "read the latest release of {repository} on GitHub"
        )))?;
        let release = match release {
            Ok(release) => release,
            Err(missing) => {
                tracing::warn!(
                    repository,
                    "GitHub has no release of a repository, or does not show the key one"
                );

                return Ok(Err(missing));
            }
        };

        Ok(Ok(GithubRelease {
            repository: repository.to_owned(),
            tag: release.tag_name,
            url: release.html_url,
            published_at: release.published_at,
        }))
    }
}
