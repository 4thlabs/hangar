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
//!
//! A read made of several values, the containers or the swarm with the store's apps, and the images with what the
//! registries served, is built by one function from its parts as served, a value or an error each: the route calls it
//! on what it reads, and the stream on what each follower told last. A read that fails lists no version, and the
//! stream tells `failing` for the kind whose part serves nothing.

use std::collections::BTreeSet;
use std::future::ready;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use futures::future::Either;
use futures::stream::{self, BoxStream};
use futures::{Stream, StreamExt};
use hangar_api::{Change, ChangesServer, ComposeBatch, ErrorCode, Follow, Shown, ShownVersion};
use hangar_core::{
    Category, ComposeContainers, DockerOverview, ImageDigests, RegistryDigests, StoreApp, SwarmView,
};
use quoll::{Events, Response, Result};
use quoll_cache::Changes;
use tokio::sync::broadcast::{self, error::RecvError};

use crate::App;
use crate::auth::SignedIn;
use crate::compose::ComposeState;
use crate::docker::{ContainersView, DockerChange, DockerState, ImagesView};
use crate::store_files::{Apps, StoreFiles};
use crate::swarm::{SwarmRead, SwarmState};

/// What tells one value, or a few, to a follow stream.
pub(crate) type Told = BoxStream<'static, Change>;

/// What a read of a value is served, as its [`Changes`] tells it: the value, or the error of its last load.
pub(crate) type Served<V> = std::result::Result<V, quoll_cache::Error>;

/// The part of a followed read made of several values that serves nothing: the read fails, with that part's answer.
#[derive(Debug, Clone)]
pub(crate) enum NotServed {
    /// The containers.
    Containers(quoll_cache::Error),
    /// The store's apps.
    Apps(quoll_cache::Error),
    /// The swarm.
    Swarm(quoll_cache::Error),
}

impl NotServed {
    /// What the route answers, once logged.
    pub(crate) fn answer(&self) -> quoll::Error {
        match self {
            Self::Containers(error) => DockerState::unavailable("containers", error),
            Self::Apps(error) => StoreFiles::failure(ErrorCode::AppsUnreadable, error),
            Self::Swarm(error) => SwarmState::load_failed(error),
        }
    }
}

/// A followed read made of two values, built from both as a read is served them: the one function that the route
/// calls on what it reads and the stream on what the followers told last, so that what the stream tells is what the
/// next read answers, a failure included.
pub(crate) trait Joined: Sized {
    /// The first value.
    type First: Clone + Send + Sync + 'static;
    /// The second value.
    type Second: Clone + Send + Sync + 'static;

    /// What a read made of `first` and `second`, each as it is served, answers.
    ///
    /// # Errors
    ///
    /// The part the read fails on.
    fn of(
        first: &Served<Self::First>,
        second: &Served<Self::Second>,
    ) -> std::result::Result<Self, NotServed>;

    /// The version a read of it lists.
    fn version(&self) -> String;
}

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
    told_joined::<ContainersView>(Shown::Containers, containers, apps)
}

/// What tells `shown`, a read made of two values as `J` joins them, each as the follower of `first` or `second` tells
/// what a read is served: once both have told it, each change of either that changes what the reads answer, its
/// version, or `failing` while they fail. A part not told yet tells nothing, as a read waits for it.
pub(crate) fn told_joined<J: Joined>(
    shown: Shown,
    first: Changes<J::First>,
    second: Changes<J::Second>,
) -> Told {
    let first = served(first).map(Either::Left);
    let second = served(second).map(Either::Right);

    stream::select(first, second)
        .scan(BothServed::default(), move |both, next| {
            ready(Some(both.told(&shown, next, |first, second| {
                J::of(first, second).ok().map(|joined| joined.version())
            })))
        })
        .filter_map(ready)
        .boxed()
}

/// What the two followers of [`told_joined`] told last, and the change told from them: the last value served of each
/// part of one read, kept by one stream and dropped with it, as RxJS's `combineLatest` keeps them.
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
        let checks = self.docker.subscribe();
        let batches = self.docker.subscribe();
        let docker = &self.docker;
        let compose = Arc::clone(&self.compose);
        let mut values = vec![
            containers_told(
                docker.containers_changes(),
                self.store.files().apps_changes(),
            ),
            Self::images_told(Arc::clone(docker), checks),
            told(Shown::Overview, docker.overview_changes(), |overview| {
                Some(overview_version(overview))
            }),
            stream::once(ready(Self::batches(&self.compose))).boxed(),
            Self::each(batches, DockerChange::Batches)
                .map(move |()| Self::batches(&compose))
                .boxed(),
        ];

        if follow.swarm {
            values.push(told_joined::<SwarmRead>(
                Shown::Swarm,
                docker.swarm_changes(),
                self.store.files().apps_changes(),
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

    /// Each `change` of `changes`, and each time too many went by to tell which.
    fn each(
        changes: broadcast::Receiver<DockerChange>,
        change: DockerChange,
    ) -> impl Stream<Item = ()> + Send + 'static {
        stream::unfold(changes, move |mut changes| async move {
            loop {
                match changes.recv().await {
                    Ok(next) if next != change => {}
                    Ok(_) | Err(RecvError::Lagged(_)) => return Some(((), changes)),
                    Err(RecvError::Closed) => return None,
                }
            }
        })
    }

    /// Tells the images as a read is served them, at each change of the images and at each image check of `checks`,
    /// joined with what the registries served as [`ImagesView`] joins them for the reads: never `failing`, as a read of
    /// the apps does not fail on the images. A check before the images' first load tells them as not read, as a read
    /// that does not get them in time.
    fn images_told(docker: Arc<DockerState>, checks: broadcast::Receiver<DockerChange>) -> Told {
        let loads = served(docker.images_changes()).map(Some);
        let checks = Self::each(checks, DockerChange::Images).map(|()| None);

        stream::select(loads, checks)
            .scan(
                None,
                move |images: &mut Option<Served<Arc<ImageDigests>>>, next| {
                    if let Some(served) = next {
                        *images = Some(served);
                    }

                    let view = ImagesView::of(images.as_ref(), docker.registry_digests());

                    ready(Some(Change {
                        shown: Shown::Images,
                        failing: false,
                        version: Some(view.version()),
                    }))
                },
            )
            .boxed()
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

    #[tokio::test(start_paused = true)]
    async fn keeps_the_parts_of_a_joined_read_for_one_stream_alone_a_new_one_told_what_the_cache_serves()
     {
        let media = "categories:\n  - { name: Media, color: '#a855f7', stacks: [alpha] }\n";
        let films = "categories:\n  - { name: Films, color: '#a855f7', stacks: [alpha] }\n";
        let containers = Arc::new(Mutex::new(Some(Arc::new(ComposeContainers::default()))));
        let store = Arc::new(Mutex::new(Some(Arc::new(apps(media)))));
        let containers_cache = cache_of(&containers);
        let apps_cache = cache_of(&store);
        let version = async || {
            let apps = apps_cache.get().await.expect("the apps");

            containers_version(
                &ComposeContainers::default(),
                &apps.installed(),
                &apps.config.categories,
            )
        };
        let mut first = containers_told(containers_cache.changes(), apps_cache.changes());

        assert_eq!(
            first.next().await.expect("the state").version,
            Some(version().await)
        );

        *store.lock().expect("no test panics with the lock") = Some(Arc::new(apps(films)));
        apps_cache.refresh().await.expect("reloaded");

        let changed = first.next().await.expect("the change");

        drop(first);

        // A stream opened after the change, the first one gone: what it keeps is its own, from the cache.
        let mut second = containers_told(containers_cache.changes(), apps_cache.changes());
        let state = second.next().await.expect("the state");

        assert_eq!(state, changed, "the same change, from the cache alone");
        assert_eq!(state.version, Some(version().await), "the next read's");
        assert!(second.next().now_or_never().is_none(), "told once");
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

#[cfg(test)]
mod family;
