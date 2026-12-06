//! The api: its prefix, and the groups it serves, each written in the module of its area. Its schemes, the cookies of
//! the page, are the contract's own types, in `auth`: each has a name over HTTPS and another over plain HTTP.

quoll::api! {
    /// Hangar runs the apps of one Docker host, or of its swarm, each app a compose project.
    ///
    /// The apps come from the store, a git repository that Hangar clones and pulls, never pushes. Its `store/` holds
    /// one folder per app, with the app's `compose.yml`. Its one `config/hangar.yml` groups the apps, gives the order
    /// commands run them in, and lists the users. Installing an app links it into `app-installed/`, and only an
    /// installed app runs.
    ///
    /// An operation's name starts with its area. `store_*` read the store, and install, uninstall or sync it.
    /// `editor_*` read and write an app's files. `config_*` read and save `hangar.yml`. `docker_*` only read: the
    /// installed apps, their containers and logs, and the host's usage. `swarm_*` read the swarm, and those that deploy
    /// or remove a stack, change a node or its labels, or create, join or rotate the swarm change it. `compose_*` run
    /// batches and read them. `jobs_*` read the runs of the server's jobs, cancel one, or run one again. `backups_*`
    /// read the apps' backups, start one, or remove an archive. `notifications_*` read the notifications and mark them
    /// read. `self_update_*` read and start the update of Hangar itself.
    ///
    /// `compose_run` runs `up`, `restart` or `down` on installed apps, in a batch that runs on the server apart from
    /// the request. Its answer streams the batch's output. When the stream closes first, as a tool's call does once its
    /// time is up, the batch goes on, holding its apps, until it ends; `compose_output` reads its output again, by its
    /// id. How it ended on each app is the `report` of its entry in `compose_batches`, which takes no argument and
    /// lists 20 batches at most: those that run, then the newest that ended in the last five minutes.
    ///
    /// Every operation but `health_check` and those that sign in or out takes a session: the page's cookie, or a user's
    /// token as `Authorization: Bearer <token>`, which all of them take but `auth_session`. `hangar user token` prints
    /// a token and its SHA-256, which `hangar.yml` keeps as the user's `tokenHash`. Every error is a problem, in
    /// English, its code in its `type`.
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
