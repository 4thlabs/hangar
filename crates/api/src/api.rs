//! The api: its prefix, and the groups it serves, each written in the module of its area. Its schemes, the cookies of
//! the page, are the contract's own types, in `auth`: each has a name over HTTPS and another over plain HTTP.

quoll::api! {
    /// Hangar runs the apps of one Docker host, or of its swarm, each app a compose project.
    ///
    /// The apps come from the store, a git repository that Hangar clones and pulls, never pushes: one folder per app,
    /// with its `compose.yml`, and `hangar.yml`, which groups the apps and gives the order commands run them in.
    /// Installing an app links it into `app-installed/`, and only an installed app runs. The `store_*` and `editor_*`
    /// operations read and change the store and its files, `docker_*` and `swarm_*` read what the daemon runs, and
    /// `config_read` reads `hangar.yml`.
    ///
    /// `compose_run` runs `up`, `restart` or `down` on installed apps, in a batch: the batch runs on the server apart
    /// from the call, which reads its output for a while and may return before it ends. The batch goes on, holding its
    /// apps, until it ends. Its outcome, how it ended on each app, is read from `compose_batches` by the batch's id:
    /// it lists the batches that run, and the last 20 that ended in the last five minutes.
    ///
    /// Every operation but those of signing in and of health takes a session: the page's cookie, or a user's token as
    /// `Authorization: Bearer <token>`. `hangar user token` prints a token, and `hangar.yml` keeps its hash under the
    /// user. Every error is a problem, in English, its code in its `type`.
    pub api Api = "/api" {
        crate::health::Health,
        crate::auth::Auth,
        crate::store::Store,
        crate::editor::Editor,
        crate::config::Config,
        crate::env::Env,
        crate::docker::Docker,
        crate::notifications::Notifications,
        crate::compose::Compose,
        crate::swarm::Swarm,
        crate::jobs::Jobs,
        crate::backups::Backups,
        crate::widgets::Widgets,
        crate::services::Services,
        crate::changes::Changes,
        crate::self_update::SelfUpdate,
    };

}
