//! Forgejo: the repositories, and the runs of Forgejo Actions that have not finished. Forgejo has no list of the runs
//! of the whole instance, so each repository that runs Actions is asked for its own. An owner, or a repository's runs,
//! that Forgejo does not have or withholds from the key, a 404, a 403 or a 451, is left out of the card; any other
//! failure fails it, and it keeps its last value.

use futures::future::OptionFuture;
use hangar_api::{ForgejoData, ForgejoRead, ForgejoRepository, ForgejoRun};
use jiff::Timestamp;
use quoll::client;
use serde::Deserialize;

use super::card::Card;
use super::error::{Found, LoadError, Missing, gathered};
use super::fan_out::FanOut;
use super::{Declared, Service};

quoll::api! {
    /// Forgejo's API, under `/api/v1`. Its key, an access token, goes in `Authorization: Bearer ...`, which Forgejo
    /// reads as it reads `token ...`.
    #[server(none)]
    pub(super) api ForgejoApi = "/api/v1";

    #[auth(Bearer)]
    pub(super) group Repos {
        GET "/repos/search?limit={limit}&page={page}" => search(limit: u32, page: u32) -> Search;
        GET "/users/{owner}/repos?limit={limit}&page={page}"
            => owned(owner: &str, limit: u32, page: u32) -> Vec<Repository>;
        /// Forgejo reads `limit` only beside a `page`.
        GET "/repos/{owner}/{name}/actions/runs?status={status}&limit={limit}&page={page}"
            => runs(owner: &str, name: &str, status: Vec<&str>, limit: u32, page: u32) -> Runs;
    }
}

#[derive(Debug, Deserialize)]
pub(super) struct Search {
    data: Vec<Repository>,
}

/// A repository, with the fields the card reads.
#[derive(Debug, Deserialize)]
pub(super) struct Repository {
    full_name: String,
    html_url: String,
    /// Bumped by each push and each change of its settings, archiving too.
    updated_at: String,
    archived: bool,
    /// A repository with no commit yet, which runs nothing.
    empty: bool,
    /// Whether its Actions are on: a repository without answers 404 for its runs.
    has_actions: bool,
}

impl Repository {
    /// Whether it may run Actions: on, and neither archived nor empty.
    fn runs_actions(&self) -> bool {
        self.has_actions && !self.archived && !self.empty
    }

    /// The repository as the contract writes it.
    fn public(&self) -> ForgejoRepository {
        ForgejoRepository {
            full_name: self.full_name.clone(),
            url: self.html_url.clone(),
            updated_at: rfc3339(&self.updated_at),
            archived: self.archived,
        }
    }
}

#[derive(Debug, Deserialize)]
pub(super) struct Runs {
    workflow_runs: Vec<Run>,
}

/// A run, with the fields the card reads.
#[derive(Debug, Deserialize)]
struct Run {
    id: u64,
    title: String,
    status: String,
    prettyref: String,
    html_url: String,
    created: String,
    /// Go's zero time, `0001-01-01T00:00:00Z`, until it starts.
    started: String,
}

/// Forgejo's default largest page: so the most runs a repository is asked for.
const PAGE_SIZE: u32 = 50;

/// The most pages a list of repositories is read in: no bound of the card's, 50,000 repositories at Forgejo's default
/// limit, but one against a list that never ends, which fails the card rather than read on. A Forgejo or a proxy that
/// ignores `page` and answers the same page for ever fails it sooner, at its second page.
const MAX_PAGES: u32 = 1000;

/// The statuses of a run that has not finished: running, or waiting for a runner or an approval.
const ACTIVE_STATUSES: [&str; 3] = ["running", "waiting", "blocked"];

/// Forgejo, as the widgets read it.
pub(super) struct Forgejo;

impl Card for Forgejo {
    type Read = ForgejoRead;
    type Data = ForgejoData;
    type Client = ForgejoApiClient;
    /// The owners whose repositories are read; `None`, every repository the key sees.
    type Options<'a> = Option<&'a [String]>;

    const NAME: &'static str = "Forgejo";

    fn shown(widget: String, read: Self::Read) -> hangar_api::ShownCard {
        hangar_api::ShownCard::Forgejo { widget, read }
    }

    fn options<'a>(found: Declared<'a>) -> Option<Option<&'a [String]>> {
        match found {
            Declared::Forgejo { owners, .. } => Some(owners),
            _ => None,
        }
    }

    /// The client of the Forgejo of `service`, with its token.
    fn client(service: &Service) -> Result<ForgejoApiClient, LoadError> {
        service.client::<ForgejoApi>("Forgejo", service.key().map(client::bearer))
    }

    /// The parts `read` asks of Forgejo, for the repositories of `owners`, or every one its key sees, read with one
    /// client: the repositories, then the runs of those that run Actions.
    async fn load<'a>(
        client: &ForgejoApiClient,
        owners: Self::Options<'a>,
        read: ForgejoRead,
    ) -> Result<ForgejoData, LoadError> {
        let ForgejoRead { repositories, runs } = read;

        if !repositories && !runs {
            return Ok(ForgejoData {
                repositories: None,
                runs: None,
            });
        }

        let forgejo = Calls {
            client,
            fan_out: FanOut::new(),
        };
        let listed = forgejo.repositories(owners).await?;
        let runs = OptionFuture::from(runs.then(|| forgejo.runs(&listed))).await;

        Ok(ForgejoData {
            repositories: repositories.then(|| listed.iter().map(Repository::public).collect()),
            runs: runs.transpose()?,
        })
    }
}

/// The time Forgejo writes as `text`; the earliest there is for one it does not write in RFC 3339.
fn moment(text: &str) -> Timestamp {
    text.parse().unwrap_or(Timestamp::MIN)
}

/// The time Forgejo writes as `text`, in RFC 3339 to the millisecond, as the server writes its own; as it is when it
/// does not parse.
fn rfc3339(text: &str) -> String {
    text.parse::<Timestamp>()
        .map_or_else(|_| text.to_owned(), |time| format!("{time:.3}"))
}

/// The calls of a load, with its client, at most [`CONCURRENT_CALLS`](super::fan_out::CONCURRENT_CALLS) at once.
struct Calls<'a> {
    client: &'a ForgejoApiClient,
    fan_out: FanOut,
}

impl Calls<'_> {
    /// What each of `calls` gives, merged, the items missing left out: each call gives what its item has, or why it is
    /// missing. The first call that fails fails the part, and the card keeps its last value: a call that fails is no
    /// fact of the data. So does a fan-out whose every item is withheld from the key, the error to `action`.
    async fn gather<T, F>(
        &self,
        calls: Vec<F>,
        action: impl FnOnce() -> String,
    ) -> Result<Vec<T>, LoadError>
    where
        F: Future<Output = Result<Result<Vec<T>, Missing>, LoadError>>,
    {
        let items = self.fan_out.each(calls).await?;

        Ok(gathered(items, action)?.into_iter().flatten().collect())
    }

    /// The repositories of `owners`, or every one the key sees.
    async fn repositories(&self, owners: Option<&[String]>) -> Result<Vec<Repository>, LoadError> {
        let Some(owners) = owners else {
            return self.every_repository().await;
        };
        let calls: Vec<_> = owners.iter().map(|owner| self.owned(owner)).collect();

        self.gather(calls, || {
            format!(
                "list the repositories of any of the owners on Forgejo: {}",
                owners.join(", ")
            )
        })
        .await
    }

    /// The runs that have not finished in each of `listed` that runs Actions.
    async fn runs(&self, listed: &[Repository]) -> Result<Vec<ForgejoRun>, LoadError> {
        let calls: Vec<_> = listed
            .iter()
            .filter(|repository| repository.runs_actions())
            .map(|repository| self.active_runs(repository))
            .collect();

        self.gather(calls, || {
            "list the runs of any of the repositories on Forgejo".to_owned()
        })
        .await
    }

    /// Every repository the key sees, other people's public ones too.
    async fn every_repository(&self) -> Result<Vec<Repository>, LoadError> {
        let what = "the repositories Forgejo's search finds";
        let mut repositories = Vec::new();
        let mut first = None;

        for page in 1..=MAX_PAGES {
            let found = self
                .client
                .repos()
                .search(PAGE_SIZE, page)
                .await
                .map_err(LoadError::call("search Forgejo's repositories"))?
                .data;

            // An empty page is the last: a short one may not be, as Forgejo caps the limit at its `MAX_RESPONSE_ITEMS`;
            // `X-Total-Count` says it too, but a proxy may take it out.
            if found.is_empty() {
                return Ok(repositories);
            }

            Self::is_new_page(&mut first, &found, what)?;
            repositories.extend(found);
        }

        Err(Self::cut(what))
    }

    /// Fails when `found` starts with `first`, the repository the page before it started with: a Forgejo or a proxy
    /// that ignores `page` answers the same page again, and would for each of [`MAX_PAGES`]. Then keeps the first of
    /// `found` for the next page.
    fn is_new_page(
        first: &mut Option<String>,
        found: &[Repository],
        what: &str,
    ) -> Result<(), LoadError> {
        let starts = found.first().map(|repository| &repository.full_name);

        if starts.is_some() && starts == first.as_ref() {
            return Err(LoadError::refused(format!(
                "Forgejo gave the same page of {what} twice, as when it ignores the page asked: the list cannot be \
                 read whole, so the card shows none of it"
            )));
        }

        *first = starts.cloned();

        Ok(())
    }

    /// The error of a list of `what` still going past [`MAX_PAGES`]: the card fails rather than show it cut.
    fn cut(what: &str) -> LoadError {
        LoadError::refused(format!(
            "Forgejo gave {MAX_PAGES} pages of {what} with no end: the list was cut, so the card shows none of it"
        ))
    }

    /// Every repository of the user or organization `owner` that the key sees, or why the owner is missing, which is
    /// logged: one Forgejo does not have, or does not show the key. Only the first page says so: a page past it that
    /// Forgejo refuses fails the card, rather than cut the owner's list.
    async fn owned(&self, owner: &str) -> Result<Result<Vec<Repository>, Missing>, LoadError> {
        let what = format!("the repositories of {owner}");
        let mut repositories = Vec::new();
        let mut first = None;

        for page in 1..=MAX_PAGES {
            let answer = self.client.repos().owned(owner, PAGE_SIZE, page).await;
            let found = if page == 1 {
                let found = answer.item().map_err(LoadError::call(format!(
                    "list the repositories of {owner} on Forgejo"
                )))?;

                match found {
                    Ok(found) => found,
                    Err(missing) => {
                        tracing::warn!(
                            owner,
                            "leaving an owner Forgejo does not have, or does not show the key, out of the card"
                        );

                        return Ok(Err(missing));
                    }
                }
            } else {
                answer.map_err(LoadError::call(format!(
                    "list page {page} of the repositories of {owner} on Forgejo"
                )))?
            };

            // An empty page is the last, as for the search.
            if found.is_empty() {
                return Ok(Ok(repositories));
            }

            Self::is_new_page(&mut first, &found, &what)?;
            repositories.extend(found);
        }

        Err(Self::cut(&what))
    }

    /// The runs of `repository` that have not finished, or why they are missing, which is logged: Forgejo has none of
    /// it, or does not show the key, or names it with no owner, a name that is not `owner/repo`.
    async fn active_runs(
        &self,
        repository: &Repository,
    ) -> Result<Result<Vec<ForgejoRun>, Missing>, LoadError> {
        let Some((owner, name)) = repository.full_name.split_once('/') else {
            tracing::warn!(
                repository = repository.full_name,
                "leaving the runs of a name that is not a repository, owner/repo, out of the card"
            );

            return Ok(Err(Missing::Absent));
        };
        let runs = self
            .client
            .repos()
            .runs(owner, name, ACTIVE_STATUSES.to_vec(), PAGE_SIZE, 1)
            .await
            .item()
            .map_err(LoadError::call(format!(
                "list the runs of {} on Forgejo",
                repository.full_name
            )))?;
        let runs = match runs {
            Ok(runs) => runs,
            Err(missing) => {
                tracing::warn!(
                    repository = repository.full_name,
                    "leaving the runs Forgejo does not have, or does not show the key, of a repository out of the card"
                );

                return Ok(Err(missing));
            }
        };

        Ok(Ok(runs
            .workflow_runs
            .into_iter()
            .map(|run| ForgejoRun {
                id: run.id,
                repository: repository.full_name.clone(),
                created_at: rfc3339(&run.created),
                // Go's zero time, for a run that has not started, is the year 1.
                started_at: (moment(&run.started) > Timestamp::UNIX_EPOCH)
                    .then(|| rfc3339(&run.started)),
                title: run.title,
                status: run.status,
                reference: run.prettyref,
                url: run.html_url,
            })
            .collect()))
    }
}
