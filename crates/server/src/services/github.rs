//! GitHub's public API: the latest release of each repository of a widget, each kept on its own, so that every
//! placement shares them. GitHub gives 60 calls an hour without a token: each repository's release is asked again once
//! a `ttl` passes, 30 minutes by default, and a longer one asks less often. A repository GitHub has no release of, or
//! withholds from the key, is left out; GitHub's rate limit, and any other failure, fails the card.

use std::fmt;
use std::sync::Arc;

use futures::future::{self, OptionFuture};
use hangar_api::{GithubData, GithubRead, GithubRelease};
use http::StatusCode;
use http::header::RETRY_AFTER;
use quoll::client;
use serde::Deserialize;

use super::cache::Part;
use super::clients::Clients;
use super::error::{Found, LoadError, Missing, gathered};
use super::{Locator, Service};

/// The version of GitHub's REST API the contract follows.
const VERSION: &str = "2022-11-28";

quoll::api! {
    /// GitHub's REST API. Its token, when there is one, goes in `Authorization: Bearer ...`.
    #[server(none)]
    #[header("Accept" = "application/vnd.github+json")]
    #[header("X-GitHub-Api-Version" = VERSION)]
    #[error(GithubMessage)]
    api GithubApi = "";

    #[auth(Bearer)]
    group Releases {
        GET "/repos/{owner}/{repo}/releases/latest" => latest(owner: &str, repo: &str) -> Release;
    }
}

/// What GitHub answers on an error.
#[derive(Debug, Deserialize)]
struct GithubMessage {
    message: String,
}

impl fmt::Display for GithubMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// A release, with the fields the card reads.
#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    published_at: String,
}

/// GitHub, as the widgets read it: its client, and the latest release of each repository, kept by repository.
#[derive(Debug)]
pub(super) struct Github {
    clients: Arc<Clients<GithubApiClient>>,
    /// The latest release of each repository, `None` for one GitHub shows none of, kept as any answer is.
    release: Part<String, Result<GithubRelease, Missing>>,
}

impl Github {
    /// No client and no release kept yet.
    pub(super) fn new() -> Self {
        Self {
            clients: Clients::new(Self::client),
            release: Part::new("GitHub release"),
        }
    }

    /// The parts `read` asks of GitHub, for `repositories`.
    pub(super) async fn read(
        &self,
        locator: &Locator,
        repositories: &[String],
        read: GithubRead,
    ) -> Result<GithubData, Arc<LoadError>> {
        let GithubRead { releases } = read;
        let releases =
            OptionFuture::from(releases.then(|| self.releases(locator, repositories))).await;

        Ok(GithubData {
            releases: releases.transpose()?,
        })
    }

    /// The client of GitHub at the address of `service`, with its token when there is one.
    fn client(service: &Service) -> Result<GithubApiClient, LoadError> {
        service.client::<GithubApi>("GitHub", service.key().map(client::bearer))
    }

    /// The latest release of each of `repositories`, in their order. A repository GitHub shows no release of, or a
    /// name that is not one, is left out: a fact of the data. Any other failure fails the card, which keeps its last
    /// value, so that an outage or a rate limit never replaces it with one that lacks repositories.
    async fn releases(
        &self,
        locator: &Locator,
        repositories: &[String],
    ) -> Result<Vec<GithubRelease>, Arc<LoadError>> {
        let releases = future::try_join_all(
            repositories
                .iter()
                .map(|repository| self.latest(locator, repository)),
        )
        .await?;

        gathered(releases, || {
            format!(
                "read the latest release of any of the repositories on GitHub: {}",
                repositories.join(", ")
            )
        })
        .map_err(Arc::new)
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

    /// The latest release of `repository`, `owner/repo`; `None` when GitHub shows none, as for a repository with no
    /// release, renamed or private, which is kept as a release is: asked again once the `ttl` passes, not at each read.
    async fn latest(
        &self,
        locator: &Locator,
        repository: &str,
    ) -> Result<Result<GithubRelease, Missing>, Arc<LoadError>> {
        let owned = repository.to_owned();

        self.release
            .get(
                locator,
                &self.clients,
                owned.clone(),
                move |client| async move {
                    let Some((owner, repo)) = owned.split_once('/') else {
                        tracing::warn!(
                            repository = owned,
                            "leaving a name that is not a repository, owner/repo, out of GitHub's releases"
                        );

                        return Ok(Err(Missing::Absent));
                    };
                    let release = match client.releases().latest(owner, repo).await {
                        Err(error) if Self::is_rate_limited(&error) => Err(error),
                        answer => answer.item(),
                    }
                    .map_err(LoadError::call(format!(
                        "read the latest release of {owned} on GitHub"
                    )))?;
                    let release = match release {
                        Ok(release) => release,
                        Err(missing) => {
                            tracing::warn!(
                                repository = owned,
                                "GitHub has no release of a repository, or does not show the key one"
                            );

                            return Ok(Err(missing));
                        }
                    };

                    Ok(Ok(GithubRelease {
                        repository: owned.clone(),
                        tag: release.tag_name,
                        url: release.html_url,
                        published_at: release.published_at,
                    }))
                },
            )
            .await
    }
}
