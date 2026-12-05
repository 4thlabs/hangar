//! The routes of the group `Docker`: the projects and a project's detail, read from the cache, the usage of the host,
//! and the logs and the stats streamed from the daemon.

use std::collections::HashSet;
use std::error::Error as StdError;
use std::sync::Arc;

use futures::{StreamExt, stream};
use hangar_api::{
    DockerOverview, DockerServer, ErrorCode, LogEvent, ProjectDetail, ProjectSummary, Shown,
    ShownVersion, StatsFrame, Versioned,
};
use hangar_core::{ComposeContainers, DockerError};
use quoll::{Error, Events, Response, Result};

use super::stats::InstalledStats;
use super::views::{Installed, Views};
use super::{DockerState, Outdated};
use crate::App;
use crate::auth::SignedIn;
use crate::changes::{containers_version, overview_version, shown_version};
use crate::failure::Failure;
use crate::store_files::StoreFiles;

impl DockerState {
    /// What the store knows of the installed apps, from the `hangar.yml` the server keeps: both from one value, the
    /// categories those the apps were read with.
    async fn installed(&self) -> Result<Installed> {
        let apps = self
            .files
            .apps()
            .await
            .map_err(|error| StoreFiles::failure(ErrorCode::AppsUnreadable, &error))?;

        Ok(Installed {
            apps: apps.installed(),
            categories: apps.config.categories.clone(),
        })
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
        let (containers, installed) = tokio::join!(self.containers(), self.installed());
        let containers = containers.map_err(|error| Self::unavailable("containers", &error))?;
        let installed = installed?;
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
    pub(super) async fn projects(&self) -> Result<Versioned<Vec<ProjectSummary>>> {
        let (containers, installed) = tokio::join!(self.containers(), self.installed());
        let containers = containers.map_err(|error| Self::unavailable("containers", &error))?;
        let installed = installed?;
        let outdated = self.outdated(&containers, &installed.apps).await;
        let versions = Self::versions(&containers, &installed, &outdated);
        let projects = containers
            .summaries(installed.ids())
            .into_iter()
            .map(|summary| installed.summary(summary, &outdated.apps))
            .collect();

        Ok(Versioned {
            value: projects,
            versions,
        })
    }

    /// The installed app `project`, with its services.
    async fn project(&self, project: &str) -> Result<Versioned<ProjectDetail>> {
        let (containers, installed) = tokio::join!(self.containers(), self.installed());
        let containers = containers.map_err(|error| Self::unavailable("containers", &error))?;
        let installed = installed?;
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
        let outdated = self.outdated(&containers, &installed.apps).await;
        let versions = Self::versions(&containers, &installed, &outdated);

        Ok(Versioned {
            value: installed.detail(detail, &outdated.apps),
            versions,
        })
    }

    /// The versions of a read of the projects: those of the `containers` and the `installed` apps it served, and of
    /// the images its `outdated` apps were found from.
    fn versions(
        containers: &ComposeContainers,
        installed: &Installed,
        outdated: &Outdated,
    ) -> Vec<ShownVersion> {
        vec![
            shown_version(
                Shown::Containers,
                containers_version(containers, &installed.apps, &installed.categories),
            ),
            shown_version(Shown::Images, outdated.version.clone()),
        ]
    }

    /// The followed log of the container `container` of the installed app `project`, ended by [`LogEvent::End`] once
    /// the container stops, or by a problem when the daemon fails. The app is checked first: another compose project
    /// of the host is none of Hangar's.
    async fn logs(&self, project: &str, container: &str) -> Result<Events<LogEvent>> {
        self.require_installed(project).await?;

        let lines = self
            .docker
            .logs(project, container)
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
    ) -> Result<Response<Events<LogEvent>>> {
        Ok(Response::new(self.docker.logs(&project, &container).await?))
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
