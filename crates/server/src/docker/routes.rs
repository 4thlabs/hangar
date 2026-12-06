//! The routes of the group `Docker`: the projects and a project's detail, read from the cache, the usage of the host,
//! and the logs and the stats streamed from the daemon.

use std::collections::HashSet;
use std::error::Error as StdError;
use std::sync::Arc;

use futures::{StreamExt, stream};
use hangar_api::{
    DockerOverview, DockerServer, ErrorCode, Limit, LogEvent, LogRead, ProjectDetail,
    ProjectSummary, Shown, ShownVersion, StatsFrame, Versioned,
};
use hangar_core::DockerError;
use quoll::{Error, Events, Response, Result};

use super::stats::InstalledStats;
use super::views::{ContainersView, Installed, Views};
use super::{DockerState, ImagesView};
use crate::App;
use crate::auth::SignedIn;
use crate::changes::{Joined, NotServed, overview_version, read_joined, shown_version};
use crate::failure::Failure;

impl DockerState {
    /// What the store knows of the installed apps, from the `hangar.yml` the server keeps: both from one value, the
    /// categories those the apps were read with.
    async fn installed(&self) -> Result<Installed> {
        let apps = self
            .files
            .apps()
            .await
            .map_err(|error| NotServed::Apps(error).answer())?;

        Ok(Installed::of(&apps))
    }

    /// The containers and the store's apps, each as a read is served it, joined by [`ContainersView::of`] as the follow
    /// stream joins them.
    async fn containers_view(&self) -> Result<ContainersView> {
        read_joined::<ContainersView>(self.containers(), self.files.apps())
            .await
            .map_err(|failed| failed.answer())
    }

    /// The 404 of `project` when it is not an installed app.
    async fn require_installed(&self, project: &str) -> Result<()> {
        if self.installed().await?.ids().any(|id| id == project) {
            return Ok(());
        }

        Err(ErrorCode::UnknownProject {
            project: project.to_owned(),
        }
        .into())
    }

    /// The ids of the containers of the installed apps, as the cache keeps them.
    pub(super) async fn installed_containers(&self) -> Result<HashSet<String>> {
        let view = self.containers_view().await?;
        let (containers, installed) = (&view.containers, &view.installed);
        let projects: HashSet<&str> = installed.ids().collect();

        Ok(containers
            .as_slice()
            .iter()
            .filter(|container| projects.contains(container.project.as_str()))
            .map(|container| container.id.clone())
            .collect())
    }

    /// The answer of a failed read of `value` from the daemon, once logged whole with what was read: the error of a
    /// load that panicked, or was dropped, says nothing of its own of what it loaded.
    pub(crate) fn unavailable(value: &'static str, error: &dyn StdError) -> Error {
        let code = ErrorCode::DockerUnavailable;

        tracing::error!(code = code.code(), value, error = %Failure::chain(error), "{}", code.message());

        code.into()
    }

    /// Every installed app, by name.
    pub(crate) async fn projects(&self) -> Result<Versioned<Vec<ProjectSummary>>> {
        let view = self.containers_view().await?;
        let (containers, installed) = (&view.containers, &view.installed);
        let images = self.images_view().await;
        let outdated = images.outdated(containers, &installed.apps);
        let versions = Self::versions(&view, &images);
        let projects = containers
            .summaries(installed.ids())
            .into_iter()
            .map(|summary| installed.summary(summary, &outdated))
            .collect();

        Ok(Versioned {
            value: projects,
            versions,
        })
    }

    /// The installed app `project`, with its services.
    async fn project(&self, project: &str) -> Result<Versioned<ProjectDetail>> {
        let view = self.containers_view().await?;
        let (containers, installed) = (&view.containers, &view.installed);
        let detail = containers
            .detail(project, installed.ids())
            .map_err(|error| match error {
                DockerError::NotFound { .. } => ErrorCode::UnknownProject {
                    project: project.to_owned(),
                }
                .into(),
                other @ (DockerError::UnsupportedHost { .. }
                | DockerError::UnsupportedTls
                | DockerError::Daemon { .. }) => Self::unavailable("containers", &other),
            })?;
        let images = self.images_view().await;
        let outdated = images.outdated(containers, &installed.apps);
        let versions = Self::versions(&view, &images);

        Ok(Versioned {
            value: installed.detail(detail, &outdated),
            versions,
        })
    }

    /// The versions of a read of the projects: those of the `containers` and the store's apps it served, and of the
    /// `images` its outdated apps were found from.
    fn versions(containers: &ContainersView, images: &ImagesView) -> Vec<ShownVersion> {
        vec![
            shown_version(Shown::Containers, containers.version()),
            shown_version(Shown::Images, images.version()),
        ]
    }

    /// The followed log of the container `container` of the installed app `project`, from the read's `tail`, ended by
    /// [`LogEvent::End`] once the container stops, or by a problem when the daemon fails. The app is checked first:
    /// another compose project of the host is none of Hangar's.
    async fn logs(
        &self,
        project: &str,
        container: &str,
        read: LogRead,
    ) -> Result<Events<LogEvent>> {
        self.require_installed(project).await?;

        let lines = self
            .docker
            .logs(project, container, read.tail.map(Limit::get))
            .await
            .map_err(|error| match error {
                DockerError::NotFound { .. } => ErrorCode::UnknownContainer {
                    project: project.to_owned(),
                    container: container.to_owned(),
                }
                .into(),
                other @ (DockerError::UnsupportedHost { .. }
                | DockerError::UnsupportedTls
                | DockerError::Daemon { .. }) => Self::unavailable("logs", &other),
            })?;
        let events = lines
            .map(|line| {
                line.map(|line| LogEvent::Line { line })
                    .map_err(|error| Self::unavailable("logs", &error))
            })
            .chain(stream::once(async { Ok(LogEvent::End) }));

        Ok(Events::try_new(events))
    }

    /// A frame of the usage of the running containers of the installed apps every second, its first sampled before
    /// the answer, so that a daemon that does not answer is a 503 rather than an empty stream. The daemon samples every
    /// compose project of the host: the others are none of the page's, as for the logs.
    async fn stats(self: &Arc<Self>) -> Result<Events<StatsFrame>> {
        let frames = self
            .docker
            .stats()
            .await
            .map_err(|error| Self::unavailable("stats", &error))?;

        Ok(Events::try_new(InstalledStats::follow(self, frames).await?))
    }
}

impl DockerServer for App {
    async fn projects(&self, _: &SignedIn) -> Result<Response<Versioned<Vec<ProjectSummary>>>> {
        Ok(Response::new(self.docker.projects().await?))
    }

    async fn project(
        &self,
        _: &SignedIn,
        project: String,
    ) -> Result<Response<Versioned<ProjectDetail>>> {
        Ok(Response::new(self.docker.project(&project).await?))
    }

    async fn logs(
        &self,
        _: &SignedIn,
        project: String,
        container: String,
        read: LogRead,
    ) -> Result<Response<Events<LogEvent>>> {
        Ok(Response::new(
            self.docker.logs(&project, &container, read).await?,
        ))
    }

    async fn stats(&self, _: &SignedIn) -> Result<Response<Events<StatsFrame>>> {
        Ok(Response::new(self.docker.stats().await?))
    }

    async fn overview(&self, _: &SignedIn) -> Result<Response<Versioned<DockerOverview>>> {
        let overview = self
            .docker
            .overview()
            .await
            .map_err(|error| DockerState::unavailable("overview", &error))?;

        Ok(Response::new(Versioned {
            value: Views::overview(&overview),
            versions: vec![shown_version(Shown::Overview, overview_version(&overview))],
        }))
    }
}
