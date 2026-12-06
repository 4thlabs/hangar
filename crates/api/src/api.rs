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
    /// An operation's name starts with its area. The tools of `/mcp` are those of these areas:
    ///
    /// - `store_*` read the store and its apps, sync it, and install or uninstall an app. A sync pulls the store and
    ///   links again every app `hangar.yml` lists, one uninstalled too. An uninstall runs `docker compose down` first.
    /// - `editor_*` read and write an app's files, and create an app.
    /// - `config_read` reads `hangar.yml`.
    /// - `docker_*` only read: the installed apps, their containers and logs, and the host's usage.
    /// - `swarm_*` read the swarm, deploy or remove a stack, and change a node or its labels.
    /// - `compose_*` run batches and read them.
    /// - `jobs_*` read the runs of the server's jobs, cancel one, or run one again, which does its work again: the
    ///   update of the apps pulls and recreates every app that has an update, and a backup archives its app.
    /// - `backups_*` read the apps' backups, back one up now, or remove an archive.
    /// - `notifications_list` reads the notifications.
    /// - `self_update_*` read and start the update of Hangar itself.
    ///
    /// The tools leave out what only the page calls: `config_save`; `swarm_init`, `swarm_join`,
    /// `swarm_join_commands` and `swarm_rotate_token`, which rotates a join token; the notifications' stream and read
    /// state; `backups_download`; and the areas `auth_*`, `env_*`, which reads and saves `.env.global`, `changes_*`,
    /// `services_*`, `widgets_*` and `health_*`.
    ///
    /// `compose_run` runs `up`, `restart` or `down` on installed apps, in a batch that runs on the server apart from
    /// the request. Its answer streams the batch's output. When the stream closes first, as a tool's call does once
    /// its time is up or it has read its count of items, the batch goes on, holding its apps, until it ends;
    /// `compose_output` reads its output again, by its id. How it ended on each app is the `report` of its entry in
    /// `compose_batches`, which takes no argument. It lists, by id, every batch that runs, and the newest that ended in
    /// the last five minutes while the list holds no more than 20.
    ///
    /// Every operation but `health_check`, `auth_options` and those that sign in or out takes a session: the page's
    /// cookie, or a user's token as `Authorization: Bearer <token>`, which all of them take but `auth_session`.
    /// `hangar user token` prints a token and its SHA-256, which `hangar.yml` keeps as the user's `tokenHash`, or
    /// Hangar's environment as `<NAME>_TOKEN_HASH`. Every error is a problem, in English, its code in its `type`.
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
