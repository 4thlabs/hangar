//! The route of the group `Follow`: one stream per page of what it shows, each change a notice to read a value again,
//! or to mark it while its reloads fail. Each value is told by what keeps it: quoll-cache's [`Changes`] for the values
//! it keeps, the store's apps for which apps are installed, and the server's [`DockerChanges`](crate::docker) for an
//! image check and the compose batches, which are no value of quoll-cache.

use std::future::ready;
use std::sync::Arc;

use futures::stream::{self, BoxStream};
use futures::{FutureExt, StreamExt};
use hangar_api::{Change, FollowRequest, FollowServer, Shown};
use quoll::{Events, Response, Result};
use quoll_cache::Changes;
use tokio::sync::broadcast::{self, error::RecvError};

use crate::App;
use crate::auth::SignedIn;
use crate::docker::{DockerChange, DockerState};
use crate::store_files::Apps;

/// What tells one value, or a few, to a follow stream.
pub(crate) type Told = BoxStream<'static, Change>;

/// What `changes` tells of `shown`: each state it gives, `failing` when it is a failure, whose error quoll-cache logs.
/// A followed value is never evicted: it ends with them, as the server stops.
pub(crate) fn told<V: Clone + Send + Sync + 'static>(shown: Shown, changes: Changes<V>) -> Told {
    stream::unfold(changes, move |mut changes| {
        let shown = shown.clone();

        async move {
            let next = changes.next().await?;

            Some((
                Change {
                    shown,
                    failing: next.is_err(),
                },
                changes,
            ))
        }
    })
    .boxed()
}

/// Whether the value that `changes` follows is failing now: its last load failed, a value kept or not. quoll-cache gives
/// the state to a new follower first, at once when there is one: what a change told by another source carries, so that
/// it does not clear the mark of a value that still fails. A value whose first load runs is not failing yet.
fn is_failing<V: Clone>(mut changes: Changes<V>) -> bool {
    matches!(changes.next().now_or_never(), Some(Some(Err(_))))
}

impl App {
    /// The changes of what a page shows, as `request` says: the containers, the images, the overview and the batches,
    /// the swarm when it asks, and each card it names that `hangar.yml` places.
    async fn changes(&self, request: FollowRequest) -> Told {
        // Subscribed first: a change while the rest is followed is told.
        let docker_changes = self.docker.subscribe();
        // Its first change, the apps as they are, is the state the containers' own first change tells.
        let apps = self.store.files().apps_changes();
        let mut values = vec![
            told(Shown::Containers, self.docker.containers_changes()),
            Self::installed(Arc::clone(&self.docker), apps),
            told(Shown::Images, self.docker.images_changes()),
            told(Shown::Overview, self.docker.overview_changes()),
            stream::once(ready(Change {
                shown: Shown::Batches,
                failing: false,
            }))
            .boxed(),
            Self::docker_changes(Arc::clone(&self.docker), docker_changes),
        ];

        if request.swarm {
            values.push(told(Shown::Swarm, self.docker.swarm_changes()));
        }

        values.extend(self.services.follow(request.cards).await);

        stream::select_all(values).boxed()
    }

    /// Tells the containers at each change of the store's `apps` but their first: which apps are installed, and how
    /// `hangar.yml` files them. A failure to read them again is no change: their last whole value stands. Each is
    /// `failing` while the containers are.
    fn installed(docker: Arc<DockerState>, apps: Changes<Arc<Apps>>) -> Told {
        stream::unfold(apps, |mut apps| async move {
            let next = apps.next().await?;

            Some((next, apps))
        })
        .skip(1)
        .filter_map(move |next| {
            ready(next.is_ok().then(|| Change {
                shown: Shown::Containers,
                failing: is_failing(docker.containers_changes()),
            }))
        })
        .boxed()
    }

    /// Tells the images at an image check's end, `failing` while they are, and the batches as one starts or ends, of
    /// `changes`; both when too many went by to tell which. The containers are told by their own changes and the
    /// store's apps.
    fn docker_changes(
        docker: Arc<DockerState>,
        changes: broadcast::Receiver<DockerChange>,
    ) -> Told {
        stream::unfold(changes, move |mut changes| {
            let docker = Arc::clone(&docker);

            async move {
                loop {
                    let images = || Change {
                        shown: Shown::Images,
                        failing: is_failing(docker.images_changes()),
                    };
                    let batches = Change {
                        shown: Shown::Batches,
                        failing: false,
                    };
                    let told = match changes.recv().await {
                        Ok(DockerChange::Containers) => continue,
                        Ok(DockerChange::Images) => vec![images()],
                        Ok(DockerChange::Batches) => vec![batches],
                        Err(RecvError::Lagged(_)) => vec![images(), batches],
                        Err(RecvError::Closed) => return None,
                    };

                    return Some((stream::iter(told), changes));
                }
            }
        })
        .flatten()
        .boxed()
    }
}

impl FollowServer for App {
    async fn follow(
        &self,
        _: &SignedIn,
        request: FollowRequest,
    ) -> Result<Response<Events<Change>>> {
        Ok(Response::new(Events::new(self.changes(request).await)))
    }
}
