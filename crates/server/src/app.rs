//! The server's state, its router, and the layers it is served with.

use std::sync::Arc;

use axum::middleware;
use hangar_api::{Api, ApiServices};
use quoll::server;
use quoll::tools::{self, Tools};

use hangar_core::{Docker, Runtime};

use crate::Settings;
use crate::app_locks::AppLocks;
use crate::auth::{Auth, AuthBodyLimit, OriginCheck};
use crate::backups::Backups;
use crate::compose::ComposeState;
use crate::docker::{DockerChanges, DockerState};
use crate::jobs::{Clock, HangarJobs, Jobs, Updates};
use crate::notifications::Notifier;
use crate::self_update::SelfUpdateState;
use crate::services::ServicesState;
use crate::store::StoreState;
use crate::store_files::StoreFiles;
use crate::swarm::SwarmState;
use crate::trailing_slash::TrailingSlash;
use crate::widgets::WidgetsState;

/// The state the routes run on, which each group of the contract is implemented for; its clones share it.
#[derive(Debug, Clone)]
pub struct App {
    pub(crate) auth: Arc<Auth>,
    pub(crate) store: Arc<StoreState>,
    pub(crate) docker: Arc<DockerState>,
    pub(crate) notifier: Notifier,
    pub(crate) compose: Arc<ComposeState>,
    pub(crate) swarm: Arc<SwarmState>,
    pub(crate) jobs: Arc<Jobs>,
    pub(crate) backups: Arc<Backups>,
    pub(crate) widgets: Arc<WidgetsState>,
    pub(crate) services: Arc<ServicesState>,
    pub(crate) self_update: Arc<SelfUpdateState>,
}

impl App {
    /// The state of a server of `settings` on the daemon of `docker`, its commands, `git` and `docker compose`, run as
    /// children of this process.
    pub async fn new(settings: &Settings, docker: Docker) -> Self {
        Self::with_runtime(settings, Runtime::new(), docker).await
    }

    /// The state of a server of `settings` on the daemon of `docker`, its commands run by `runtime`: with the variables
    /// it sets, as a `PATH` that finds another `docker`, or the cancellation that stops them. The notifications are read
    /// from their file of the data directory.
    pub async fn with_runtime(settings: &Settings, runtime: Runtime, docker: Docker) -> Self {
        // The store's files, the last whole value of each, reloaded as they change, and watched: one value each for
        // every state that reads them.
        let files = StoreFiles::of(settings, runtime.clone());
        let docker_changes = DockerChanges::new();
        let notifier = Notifier::load(&settings.data_dir).await;
        let locks = Arc::new(AppLocks::default());
        let self_update = SelfUpdateState::new(settings, docker.clone());
        let docker_state = DockerState::new(files.clone(), docker.clone(), docker_changes.clone());
        let updates = Updates::new(
            settings,
            files.clone(),
            runtime.clone(),
            docker,
            Arc::clone(&docker_state),
            notifier.clone(),
            Arc::clone(&locks),
        );
        let swarm = SwarmState::new(
            settings,
            files.clone(),
            runtime.clone(),
            Arc::clone(&docker_state),
            notifier.clone(),
            Arc::clone(&locks),
        );
        let backups = Arc::new(Backups::new(
            settings,
            files.clone(),
            runtime.clone(),
            Arc::clone(&locks),
            notifier.clone(),
        ));

        Self {
            auth: Arc::new(Auth::new(settings, files.clone())),
            store: StoreState::new(
                settings,
                files.clone(),
                runtime.clone(),
                docker_changes,
                notifier.clone(),
                Arc::clone(&locks),
                Arc::clone(&swarm),
            ),
            widgets: WidgetsState::new(settings, files.clone()),
            services: ServicesState::new(settings, files.clone()),
            self_update,
            compose: ComposeState::new(
                settings,
                files,
                runtime,
                Arc::clone(&docker_state),
                notifier.clone(),
                locks,
            ),
            swarm,
            docker: docker_state,
            notifier,
            jobs: HangarJobs::scheduler(updates, Arc::clone(&backups), Clock::System),
            backups,
        }
    }

    /// Readies the state as the server starts: the password check, the log of who may sign in, and how, and the
    /// daemon's events followed, which keep what the server reads of Docker fresh.
    pub async fn start(&self) {
        self.docker.follow();
        self.auth.start().await;
    }

    /// Starts the jobs' crons, those of the backups read from `hangar.yml` and again each time it is saved or pulled,
    /// and an image check at once: apart from [`start`](Self::start), so that a test of the routes runs no job it does
    /// not ask for.
    pub async fn start_jobs(&self) {
        HangarJobs::start(&self.jobs, self.store.files().config_changes());
    }

    /// Ends the state once the server has stopped serving: the jobs are stopped, those that run waited for, as a
    /// backup ends by starting again what it stopped; then what was changed of the notifications and is not saved yet
    /// is saved, the saves running waited for.
    pub async fn stop(&self) {
        self.jobs.stop().await;
        self.notifier.flush().await;
    }
}

/// The routes of the contract, served by `app`, and its MCP endpoint at `/mcp`: the operations an agent may call, as
/// tools, each a call of its route with the MCP request's credentials.
///
/// # Errors
///
/// A [`tools::Error`] when a name of the selection is no group or operation of the contract, so that a renamed route
/// stops the start rather than drop a tool.
pub fn router(app: App) -> Result<axum::Router, tools::Error> {
    let api = Api::router(ApiServices {
        health: app.clone(),
        auth: app.clone(),
        store: app.clone(),
        editor: app.clone(),
        config: app.clone(),
        env: app.clone(),
        docker: app.clone(),
        notifications: app.clone(),
        compose: app.clone(),
        swarm: app.clone(),
        jobs: app.clone(),
        backups: app.clone(),
        widgets: app.clone(),
        services: app.clone(),
        changes: app.clone(),
        self_update: app,
    });
    // The groups an agent operates the host with. Left out: `Auth`, a password sent to the model; `Changes`, the
    // page's follow stream; `Env`, every value of `.env.global`; `Services` and `Widgets`, the dashboard's reads of
    // third-party data; `Health`, of no use to an agent.
    let tools = Tools::new(Api::openapi(), api.clone())
        .only([
            "Store",
            "Editor",
            "Config",
            "Docker",
            "Compose",
            "Swarm",
            "Jobs",
            "Backups",
            "Notifications",
            "SelfUpdate",
        ])?
        .without([
            // The page's mechanics: the bell's stream and its read state.
            "notifications_events",
            "notifications_read",
            "notifications_seen",
            // Secrets in the answer: the swarm's join tokens.
            "swarm_join_commands",
            // Who may reach Hangar or join the cluster: the users of `hangar.yml`, and the swarm's membership.
            "config_save",
            "swarm_init",
            "swarm_join",
            "swarm_rotate_token",
        ])?;

    Ok(api.merge(tools.mcp("/mcp")?))
}

/// The server, as `main` serves it and the tests too: an id and a span per request, answers compressed as the caller
/// accepts but streams, a request that changes something refused from another origin than `HANGAR_URL`'s, the bodies
/// of signing in bounded to 16 KiB, a path with a final `/` redirected to the one without, and the page when
/// `settings` names one. A client that stops
/// reading is cut after quoll's default `send_timeout`.
pub fn server(settings: &Settings) -> server::Builder {
    let builder = server::builder()
        .with(server::request_id())
        .with(server::trace())
        .with(server::compression())
        .with(middleware::from_fn_with_state(
            OriginCheck::new(&settings.auth.url),
            OriginCheck::check,
        ))
        .with(middleware::from_fn(AuthBodyLimit::limit))
        .with(middleware::from_fn_with_state(
            TrailingSlash::new(settings.page.clone()),
            TrailingSlash::redirect,
        ));

    match &settings.page {
        Some(page) => builder.page(page),
        None => builder,
    }
}
