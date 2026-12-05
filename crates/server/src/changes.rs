//! The route of the group `Changes`: one stream per page of what it shows, each change a notice to read a value again,
//! or to mark it while its route fails, with the version of the value a read is served. Each value is told by what
//! keeps it: quoll-cache's [`Changes`] for the values it keeps, the store's apps for which apps are installed, and the
//! server's [`DockerChanges`](crate::docker) for an image check and the compose batches, which are no value of
//! quoll-cache.
//!
//! A value's version is a hash of its content, by one function per kind of [`Shown`] that the stream and the routes
//! both call, each on the values it holds: a read gives the versions of the values it was built from, and is up to
//! date with a value while they equal the version told. No state is kept for it: an equal content has an equal
//! version, whichever load kept it.

use std::collections::BTreeSet;
use std::future::ready;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use futures::future::Either;
use futures::stream::{self, BoxStream};
use futures::{FutureExt, Stream, StreamExt};
use hangar_api::{Change, ChangesServer, ComposeBatch, Follow, Shown, ShownVersion};
use hangar_core::{
    Category, ComposeContainers, DockerOverview, ImageDigests, RegistryDigests, StoreApp, SwarmView,
};
use quoll::{Events, Response, Result};
use quoll_cache::Changes;
use tokio::sync::broadcast::{self, error::RecvError};

use crate::App;
use crate::auth::SignedIn;
use crate::compose::ComposeState;
use crate::docker::{DockerChange, DockerState};
use crate::store_files::Apps;
use crate::swarm::SwarmState;

/// What tells one value, or a few, to a follow stream.
pub(crate) type Told = BoxStream<'static, Change>;

/// What a read of a value is served, as its [`Changes`] tells it: the value, or the error of its last load.
pub(crate) type Served<V> = std::result::Result<V, quoll_cache::Error>;

/// The version of `value`: a hash of its content, by its `Hash`, which is consistent with its `PartialEq`. Equal for
/// equal contents, within a build of the server: another may hash otherwise, which costs a page one read per value.
fn version<T: Hash + ?Sized>(value: &T) -> String {
    let mut hasher = DefaultHasher::new();

    value.hash(&mut hasher);

    format!("{:016x}", hasher.finish())
}

/// The version of [`Shown::Containers`]: the `containers`, and what the reads take of the store's apps, the
/// `installed` ones and the `categories` of `hangar.yml`. An app that is not installed changes none of them.
pub(crate) fn containers_version(
    containers: &ComposeContainers,
    installed: &[StoreApp],
    categories: &[Category],
) -> String {
    version(&(containers, installed, categories))
}

/// The version of [`Shown::Images`]: the image `digests` read, `None` when a read did not get them in time, and the
/// digests the `registry` served at the image checks, not which check served them. Before the first check no app shows
/// an update, whatever the digests: a read takes none then, and neither does its version.
pub(crate) fn images_version(digests: Option<&ImageDigests>, registry: &RegistryDigests) -> String {
    let digests = digests.filter(|_| !registry.is_empty());
    let served: Vec<(&str, &str)> = registry.served().collect();

    version(&(digests, served))
}

/// The version of [`Shown::Overview`].
pub(crate) fn overview_version(overview: &DockerOverview) -> String {
    version(overview)
}

/// The version of [`Shown::Batches`]: the `batches` as the listing shows them.
pub(crate) fn batches_version(batches: &[ComposeBatch]) -> String {
    version(batches)
}

/// The version of [`Shown::Swarm`]: the `swarm`, and the stacks the reads mark `manageable`, which the store's apps
/// say.
pub(crate) fn swarm_version(swarm: &SwarmView, manageable: &BTreeSet<String>) -> String {
    version(&(swarm, manageable))
}

/// The version of a [`Shown::Card`]: the `card` as its route answers it.
pub(crate) fn card_version<T: Hash>(card: &T) -> String {
    version(card)
}

/// `shown` at `version`, as a read lists it.
pub(crate) fn shown_version(shown: Shown, version: String) -> ShownVersion {
    ShownVersion { shown, version }
}

/// What a read of the value that `changes` follows is served, as quoll-cache tells a new follower first, at once when
/// it can: the value served, failing or not, or the error of its last load when none is. `None` while its first load
/// runs. A peek of a key already followed, for a change told by another source: a read of the cache would ask a load
/// at once of a value it does not serve, past the wait of its failures.
pub(crate) fn state_now<V: Clone>(mut changes: Changes<V>) -> Option<Served<V>> {
    changes.next().now_or_never().flatten()
}

/// What `changes` tells of `shown`: what a read is served, as quoll-cache tells it, with the `version` of the value,
/// even while its reloads fail; `failing`, with no version, once no value is served, the error logged by quoll-cache.
/// A followed value is never evicted: it ends with them, as the server stops.
pub(crate) fn told<V, F>(shown: Shown, changes: Changes<V>, version: F) -> Told
where
    V: Clone + Send + Sync + 'static,
    F: Fn(&V) -> Option<String> + Send + 'static,
{
    served(changes)
        .map(move |served| told_of(shown.clone(), served, &version))
        .boxed()
}

/// What a read of the value that `changes` follows is served, at each change, as quoll-cache tells it.
fn served<V: Clone + Send + Sync + 'static>(
    changes: Changes<V>,
) -> impl Stream<Item = Served<V>> + Send + 'static {
    stream::unfold(changes, |mut changes| async move {
        let next = changes.next().await?;

        Some((next, changes))
    })
}

/// The change of `shown` that `served` tells: the `version` of the value a read is served, or `failing` when none is.
fn told_of<V>(
    shown: Shown,
    served: Served<V>,
    version: impl FnOnce(&V) -> Option<String>,
) -> Change {
    Change {
        shown,
        failing: served.is_err(),
        version: served.ok().and_then(|value| version(&value)),
    }
}

/// What tells [`Shown::Containers`]: the `containers`, and the store's `apps` that the reads take with them, each as a
/// read is served it: the version of both, or `failing` while either is not served, as the reads then fail. A change
/// of an app that is not installed tells nothing.
pub(crate) fn containers_told(
    containers: Changes<Arc<ComposeContainers>>,
    apps: Changes<Arc<Apps>>,
) -> Told {
    told_of_both(Shown::Containers, containers, apps, |containers, apps| {
        let (containers, apps) = (containers.as_ref().ok()?, apps.as_ref().ok()?);

        Some(containers_version(
            containers,
            &apps.installed(),
            &apps.config.categories,
        ))
    })
}

/// What tells `shown`, a value built from two that `first` and `second` follow, each as a read is served it: once both
/// have told what they serve, each change of either that changes the `version` of what the reads answer, `None` while
/// they fail.
pub(crate) fn told_of_both<A, B, F>(
    shown: Shown,
    first: Changes<A>,
    second: Changes<B>,
    version: F,
) -> Told
where
    A: Clone + Send + Sync + 'static,
    B: Clone + Send + Sync + 'static,
    F: Fn(&Served<A>, &Served<B>) -> Option<String> + Send + 'static,
{
    let first = served(first).map(Either::Left);
    let second = served(second).map(Either::Right);

    stream::select(first, second)
        .scan(BothServed::default(), move |both, next| {
            ready(Some(both.told(&shown, next, &version)))
        })
        .filter_map(ready)
        .boxed()
}

/// What the two followers of [`told_of_both`] told last, and the change it told from them: a follower's own `seen`,
/// for two values, dropped with the stream.
struct BothServed<A, B> {
    first: Option<Served<A>>,
    second: Option<Served<B>>,
    told: Option<Change>,
}

impl<A, B> Default for BothServed<A, B> {
    fn default() -> Self {
        Self {
            first: None,
            second: None,
            told: None,
        }
    }
}

impl<A, B> BothServed<A, B> {
    /// The change of `shown` that `next` makes, at the `version` of both: none while one of the two has told nothing
    /// yet, or when what the reads answer stays the same.
    fn told(
        &mut self,
        shown: &Shown,
        next: Either<Served<A>, Served<B>>,
        version: impl Fn(&Served<A>, &Served<B>) -> Option<String>,
    ) -> Option<Change> {
        match next {
            Either::Left(first) => self.first = Some(first),
            Either::Right(second) => self.second = Some(second),
        }

        let version = version(self.first.as_ref()?, self.second.as_ref()?);
        let change = Change {
            shown: shown.clone(),
            failing: version.is_none(),
            version,
        };

        if self.told.as_ref() == Some(&change) {
            return None;
        }

        self.told = Some(change.clone());

        Some(change)
    }
}

impl App {
    /// The changes of what a page shows, as `follow` says: the containers, the images, the overview and the batches,
    /// the swarm when it asks, and each card it names that `hangar.yml` places.
    async fn changes(&self, follow: Follow) -> Told {
        // Subscribed first: a change while the rest is followed is told.
        let docker_changes = self.docker.subscribe();
        let docker = &self.docker;
        let images = Arc::clone(docker);
        let mut values = vec![
            containers_told(
                docker.containers_changes(),
                self.store.files().apps_changes(),
            ),
            told(Shown::Images, docker.images_changes(), move |digests| {
                Some(images.images_version(Some(digests)))
            }),
            told(Shown::Overview, docker.overview_changes(), |overview| {
                Some(overview_version(overview))
            }),
            stream::once(ready(Self::batches(&self.compose))).boxed(),
            Self::docker_changes(
                Arc::clone(docker),
                Arc::clone(&self.compose),
                docker_changes,
            ),
        ];

        if follow.swarm {
            values.push(told_of_both(
                Shown::Swarm,
                docker.swarm_changes(),
                self.store.files().apps_changes(),
                |swarm, apps| {
                    let swarm = swarm.as_ref().ok()?;
                    let manageable =
                        SwarmState::manageable(swarm, apps.as_ref().ok().map(Arc::as_ref))?;

                    Some(swarm_version(swarm, &manageable))
                },
            ));
        }

        values.extend(self.services.follow(follow.cards).await);

        stream::select_all(values).boxed()
    }

    /// The batches as they are: never failing, as the server keeps them itself.
    fn batches(compose: &ComposeState) -> Change {
        Change {
            shown: Shown::Batches,
            failing: false,
            version: Some(batches_version(&compose.views())),
        }
    }

    /// Tells the images at an image check's end, `failing` while they are, and the `compose` batches as one starts or
    /// ends, of `changes`; both when too many went by to tell which. The containers are told by their own changes and
    /// the store's apps, in [`containers_told`].
    fn docker_changes(
        docker: Arc<DockerState>,
        compose: Arc<ComposeState>,
        changes: broadcast::Receiver<DockerChange>,
    ) -> Told {
        stream::unfold(changes, move |mut changes| {
            let docker = Arc::clone(&docker);
            let compose = Arc::clone(&compose);

            async move {
                loop {
                    let told = match changes.recv().await {
                        Ok(DockerChange::Containers) => continue,
                        Ok(DockerChange::Images) => vec![Self::images(&docker)],
                        Ok(DockerChange::Batches) => vec![Self::batches(&compose)],
                        Err(RecvError::Lagged(_)) => {
                            vec![Self::images(&docker), Self::batches(&compose)]
                        }
                        Err(RecvError::Closed) => return None,
                    };

                    return Some((stream::iter(told), changes));
                }
            }
        })
        .flatten()
        .boxed()
    }

    /// The images as a read is served them, with what the registries served at the last image check: `failing`, with no
    /// version, while none are served. Before their first load, the version of no digest, as a read that cannot wait
    /// for them finds no update from them.
    fn images(docker: &DockerState) -> Change {
        match state_now(docker.images_changes()) {
            Some(state) => told_of(Shown::Images, state, |digests| {
                Some(docker.images_version(Some(digests)))
            }),
            None => Change {
                shown: Shown::Images,
                failing: false,
                version: Some(docker.images_version(None)),
            },
        }
    }
}

impl ChangesServer for App {
    async fn follow(&self, _: &SignedIn, follow: Follow) -> Result<Response<Events<Change>>> {
        Ok(Response::new(Events::new(self.changes(follow).await)))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::convert::Infallible;
    use std::sync::{Arc, Mutex};

    use futures::{FutureExt, StreamExt};
    use hangar_api::{ComposeAction, ComposeBatch, FinnhubData, FinnhubQuote, Float, Shown};
    use hangar_core::{
        ComposeContainers, Config, ContainerCounts, DockerOverview, ImageCounts, ImageDigests,
        RegistryDigests, SwarmLocalState, SwarmView, VolumeCounts,
    };
    use quoll_cache::Cache;

    use super::{
        batches_version, card_version, containers_told, containers_version, images_version,
        overview_version, swarm_version, told,
    };
    use crate::store_files::Apps;

    /// Checks the versions of a value kept by quoll-cache, loaded from `first`, then from `changed`, as `version`
    /// gives them: the one a follower is told equals the one of the next read, a reload with an equal content keeps
    /// it, as does an invalidation then a load of an equal value, in a new `Arc`, and a change gives another, told.
    async fn follows_the_content<T>(
        first: T,
        changed: T,
        version: impl Fn(&T) -> String + Clone + Send + 'static,
    ) where
        T: Clone + PartialEq + Send + Sync + 'static,
    {
        let source = Arc::new(Mutex::new(first));
        let cache: Cache<Arc<T>> =
            Cache::builder()
                .source(&source)
                .build(|source: Arc<Mutex<T>>, _| async move {
                    let value = source.lock().expect("no test panics with the lock").clone();

                    Ok::<_, Infallible>(Arc::new(value))
                });
        let versioned = version.clone();
        let mut changes = told(Shown::Overview, cache.changes(), move |value| {
            Some(versioned(value))
        });
        let read = async || version(&*cache.get().await.expect("loaded"));

        let state = changes.next().await.expect("the state");
        let first = read().await;

        assert!(!state.failing);
        assert_eq!(state.version, Some(first.clone()), "the next read's");

        let kept = cache.get().await.expect("loaded");

        cache.refresh().await.expect("reloaded");
        assert!(
            !Arc::ptr_eq(&kept, &cache.get().await.expect("loaded")),
            "another value, of an equal content"
        );
        assert_eq!(read().await, first, "an equal reload keeps it");
        assert!(changes.next().now_or_never().is_none(), "and tells nothing");

        cache.invalidate();
        assert_eq!(read().await, first, "invalidated, then loaded equal");

        *source.lock().expect("no test panics with the lock") = changed;
        cache.refresh().await.expect("reloaded");

        let change = changes.next().await.expect("the change");
        let changed = read().await;

        assert_ne!(changed, first, "a change gives another");
        assert_eq!(change.version, Some(changed), "told as the next read's");
    }

    /// The store's apps, read from `hangar_yml`.
    fn apps(hangar_yml: &str) -> Apps {
        Apps {
            config: Arc::new(Config::parse(hangar_yml).expect("a hangar.yml")),
            all: Vec::new(),
        }
    }

    #[tokio::test]
    async fn the_containers_version_follows_the_containers_and_the_apps() {
        let containers = ComposeContainers::default();

        follows_the_content(
            Arc::new(apps(
                "categories:\n  - { name: Media, color: '#a855f7', stacks: [alpha] }\n",
            )),
            Arc::new(apps(
                "categories:\n  - { name: Media, color: '#a855f7', stacks: [beta] }\n",
            )),
            move |apps: &Arc<Apps>| {
                containers_version(&containers, &apps.installed(), &apps.config.categories)
            },
        )
        .await;
    }

    /// A cache of `T`, loaded from `source`: a failure while it holds `None`.
    fn cache_of<T: Send + Sync + 'static>(source: &Arc<Mutex<Option<Arc<T>>>>) -> Cache<Arc<T>> {
        Cache::builder()
            .source(source)
            .build(|source: Arc<Mutex<Option<Arc<T>>>>, _| async move {
                let value = source.lock().expect("no test panics with the lock").clone();

                value.ok_or_else(|| std::io::Error::other("no value"))
            })
    }

    #[tokio::test(start_paused = true)]
    async fn tells_the_containers_once_both_values_are_served_failing_while_one_is_not() {
        let containers = Arc::new(Mutex::new(None));
        let store = Arc::new(Mutex::new(Some(Arc::new(apps(
            "categories:\n  - { name: Media, color: '#a855f7', stacks: [alpha] }\n",
        )))));
        let containers_cache = cache_of(&containers);
        let apps_cache = cache_of(&store);
        let mut told = containers_told(containers_cache.changes(), apps_cache.changes());
        let state = told.next().await.expect("the state");

        assert!(state.failing, "no containers served: the reads fail");
        assert_eq!(state.version, None);

        *containers.lock().expect("no test panics with the lock") =
            Some(Arc::new(ComposeContainers::default()));
        containers_cache.refresh().await.expect("loaded");

        let loaded = told.next().await.expect("the containers loaded");
        let served = apps_cache.get().await.expect("the apps");

        assert!(!loaded.failing);
        assert_eq!(
            loaded.version,
            Some(containers_version(
                &ComposeContainers::default(),
                &served.installed(),
                &served.config.categories
            ))
        );

        // Equal apps, in a new `Arc`: what the reads answer is the same.
        apps_cache.refresh().await.expect("reloaded");
        assert!(told.next().now_or_never().is_none(), "nothing told");

        *store.lock().expect("no test panics with the lock") = Some(Arc::new(apps(
            "categories:\n  - { name: Media, color: '#a855f7', stacks: [beta] }\n",
        )));
        apps_cache.refresh().await.expect("reloaded");

        let filed = told.next().await.expect("the apps filed otherwise");

        assert!(!filed.failing);
        assert_ne!(filed.version, loaded.version);
    }

    #[tokio::test]
    async fn the_images_version_follows_what_the_registries_served() {
        let digests = ImageDigests::default();

        follows_the_content(
            RegistryDigests::default(),
            [("nginx:alpine".to_owned(), "sha256:new".to_owned())]
                .into_iter()
                .collect(),
            move |registry| images_version(Some(&digests), registry),
        )
        .await;
    }

    #[test]
    fn the_images_version_takes_the_digests_only_once_the_registries_served_some() {
        let digests = ImageDigests::default();
        let none = RegistryDigests::default();
        let served: RegistryDigests = [("nginx:alpine".to_owned(), "sha256:new".to_owned())]
            .into_iter()
            .collect();

        assert_eq!(
            images_version(Some(&digests), &none),
            images_version(None, &none),
            "no update to find before the first check"
        );
        assert_ne!(
            images_version(Some(&digests), &served),
            images_version(None, &served),
            "a read that did not get them in time"
        );
    }

    #[tokio::test]
    async fn the_overview_version_follows_the_overview() {
        let overview = |running| DockerOverview {
            version: "29.0.1".to_owned(),
            memory: 16_000,
            containers: ContainerCounts {
                total: 3,
                running,
                stopped: 3 - running,
            },
            images: ImageCounts::default(),
            volumes: VolumeCounts::default(),
        };

        follows_the_content(overview(2), overview(1), overview_version).await;
    }

    #[tokio::test]
    async fn the_batches_version_follows_the_batches() {
        let batch = ComposeBatch {
            id: 1,
            action: ComposeAction::Up {
                pull: false,
                force_recreate: false,
            },
            command_line: "docker compose up -d".to_owned(),
            apps: vec!["alpha".to_owned()],
            started_at: "2026-12-04T10:00:00Z".to_owned(),
            report: None,
        };

        follows_the_content(Vec::new(), vec![batch], |batches: &Vec<ComposeBatch>| {
            batches_version(batches)
        })
        .await;
    }

    #[tokio::test]
    async fn the_swarm_version_follows_the_swarm() {
        follows_the_content(
            SwarmView::Outside {
                state: SwarmLocalState::Inactive,
                error: String::new(),
            },
            SwarmView::Worker {
                managers: vec!["10.0.0.1:2377".to_owned()],
            },
            |swarm| swarm_version(swarm, &BTreeSet::new()),
        )
        .await;
    }

    #[tokio::test]
    async fn a_card_s_version_follows_the_card_its_numbers_by_their_bits() {
        let card = |price| FinnhubData {
            quotes: Some(vec![FinnhubQuote {
                symbol: "AAPL".to_owned(),
                price: Float(price),
                change_percent: Float(0.5),
                high: Float(191.0),
                low: Float(187.0),
                open: Float(188.0),
            }]),
            profiles: None,
            closes: None,
        };

        follows_the_content(card(190.5), card(190.75), card_version).await;
        assert_ne!(card_version(&card(0.0)), card_version(&card(-0.0)));
        assert_eq!(
            card_version(&card(f64::NAN)),
            card_version(&card(f64::NAN)),
            "a NaN, equal to itself, reads nothing more"
        );
    }
}
