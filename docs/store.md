# The store

The store is a git repository you own. It holds one folder per app, each with a `compose.yml`,
and a `hangar.yml` that groups the apps and lays out the dashboard. Hangar never writes to your
remote: it clones the repository, pulls it with `--ff-only`, and runs `docker compose` against the
files it contains.

## Layout

```
your-hangar-store/
├── config/
│   └── hangar.yml              # categories, shared files, dashboard
└── store/
    ├── networks.yml            # a shared file: listed under `shared:` in hangar.yml
    ├── jellyfin/
    │   └── compose.yml
    ├── miniflux/
    │   ├── compose.yml
    │   └── miniflux.env        # an env_file next to the compose file
    └── frigate/
        ├── compose.yml
        └── config/             # the app's own runtime configuration
```

Every entry of `store/` is an app, except the ones `hangar.yml` lists as `shared`. An app id is
its folder name: lowercase letters, digits, `.`, `_` and `-`, starting with a letter or a digit.

## An app's `compose.yml`

Any valid Compose file works. Hangar reads three things from it:

```yaml
x-hangar:
  name: Jellyfin # the display name; defaults to the top-level `name`, then the capitalized folder name
  icon: https://cdn.jsdelivr.net/gh/selfhst/icons@main/webp/jellyfin.webp
services:
  jellyfin: # the main service: the one named after the app, else the first one
    image: jellyfin/jellyfin:latest
    container_name: jellyfin # the container widgets and links address; defaults to the app id
    restart: unless-stopped
    volumes:
      - ${APP_DATA_DIR}/jellyfin/config:/config
    labels:
      - traefik.enable=true # served at https://jellyfin.<DOMAIN>
```

- **`x-hangar.name`** is only a label. The Compose project is always the app id (`-p <app>`), so the
  containers keep matching the installed app whatever the display name says. A top-level `name` still
  works, but Swarm rejects it: an app with a `compose.swarm.yml` must use `x-hangar.name`.
- **`x-hangar.icon`** is the image shown in the store and on the Apps page.
  [selfh.st/icons](https://selfh.st/icons) has one for most self-hosted software.
- **`container_name`** of the main service is what Hangar links to (`https://<container>.<DOMAIN>`)
  and what widgets look up their API key under.

Every compose call passes `--env-file <data>/.env.global`, so the file can reference any variable
defined there.

You can also create and edit apps from the browser: **Store → Nouvelle app** starts from a template,
and each app has an edit page. A file is written only once `docker compose config` accepts it.
Edits land in your local clone; commit and push them from there if you want them in the remote.

## An app's `compose.swarm.yml`

An app that can also run in a Docker Swarm ships a `compose.swarm.yml` next to its `compose.yml`. It
only holds what Swarm adds or changes; Swarm merges it over `compose.yml` itself:

```bash
docker stack deploy -c compose.yml -c compose.swarm.yml miniflux
```

```yaml
# store/miniflux/compose.swarm.yml
services:
  miniflux:
    deploy:
      replicas: 2
      labels: # Traefik's Swarm provider reads these, not the container labels
        - traefik.enable=true
        - traefik.http.routers.miniflux.rule=Host(`miniflux.${DOMAIN}`)
        - traefik.http.services.miniflux.loadbalancer.server.port=8080
  db:
    deploy:
      placement:
        constraints: [node.hostname == nas] # its data lives on the nas
networks:
  proxy:
    name: hangar-overlay-net # an overlay network instead of compose's bridge, see swarm.md
    external: true
```

What Swarm accepts in the `compose.yml` it merges over:

- **No top-level `name`**: move the display name to `x-hangar.name`.
- **`depends_on` as a list** (`depends_on: [db]`): the long form with `condition: service_healthy` is
  rejected. Swarm ignores the order anyway, so the app must retry its connection.
- `container_name` and `restart` are ignored; leave them for compose.
- A bind mount (`${APP_DATA_DIR}/miniflux/db`) must exist on whichever node runs the task: pin the
  service with a placement constraint, mount the same share on every node, or use an `nfs` volume.

The store card of such an app shows a **Swarm** badge. Once installed, the app shows on the Cluster
page, which deploys its stack (see [Docker Swarm](swarm.md#deploy-it)). Compose and Swarm are independent: the app can run with compose
on Hangar's node and in the swarm at the same time, and deploying one never touches the other. Mind
the volumes both copies would share. Uninstalling the app takes both down. Deploying by hand works as well, from the CLI (`swarm miniflux deploy`) or with
`docker stack deploy`; the stack then shows on the Cluster page all the same. Hangar names the stack
after the app.

Saving either file in the editor runs `docker stack config -c compose.yml -c compose.swarm.yml` with
`.env.global` first, which works on any node, in a swarm or not.

[Docker Swarm](swarm.md) covers the rest: a complete example, volumes across nodes, and the Cluster
page.

## The global environment

`.env.global`, at the root of the data directory, is the environment every stack is composed
with. Hangar scans the installed apps — their `*.yml`, `*.yaml` and `*.env` files — for the
`${VAR}` and `$VAR` references they make, and adds the missing ones to the file, empty, so the
**Settings → Environment** page shows you what is left to fill.

Only namespaced variables are seeded:

- `APP_*` for Hangar's shared paths. `APP_DATA_DIR` is filled in for you: `<data>/app-data`.
- `<APP>_*` for each installed app, `<APP>` being its id in uppercase. An id with a dash gives
  both spellings: `sync-in` owns `SYNCIN_*` and `SYNC_IN_*`.

Anything else, like a bare `DOMAIN` or `TZ`, is yours to add. Hangar only ever adds keys: it never
overwrites a value or removes one you did not delete yourself, and it keeps a timestamped
`.env.global.<date>.bak` copy before every write.

Every compose command reads `.env.global`, and fails without it. So on a fresh data directory,
Hangar creates it before it runs the first compose command or installs the first app, from the
server or the `hangar` CLI: `APP_DATA_DIR` filled in, and the variables of every installed app
seeded, readable by its owner alone. Once it is there, it is never created again.

A widget reads its service's API key from `<CONTAINER>_API_KEY`, so `JELLYFIN_API_KEY` for the
Jellyfin widget. See [Widgets](widgets.md).

## `hangar.yml` reference

`config/hangar.yml` is validated when it is loaded and before it is saved: an invalid file is
reported with the faulty field and never written. A store without one still installs; its apps
are just left ungrouped. You can edit it in **Settings → Configuration**.

```yaml
categories:
  - name: Infrastructure
    color: "#64748b"
    stacks: [traefik, arcane, beszel]
  - name: Media
    color: "#a855f7"
    stacks: [jellyfin]
  - name: Home
    color: "#22c55e"
    stacks: [frigate, miniflux]

shared:
  - networks.yml

widgets:
  - { type: clock, column: 1 }
  - { type: docker-general-stats, column: 1 }
  - { type: jellyfin-latest, column: 2, user: thomas }
  - { type: frigate-events, column: 3, url: http://frigate:5000 }

registryThrottling: 100

backups:
  - app: jellyfin
    schedule: "30 3 * * *"
    exclude: ["**/cache/**", "**/*.log"]

users:
  - name: Thomas
    email: thomas@example.com
    passwordHash: "$argon2id$v=19$m=19456,t=2,p=1$…"
```

### `categories`

**Required.** The groups the Apps page filters by, and the order commands run in.

| Field    | Type     | Description                                       |
| -------- | -------- | ------------------------------------------------- |
| `name`   | string   | Shown in the filters, and usable as a CLI target. |
| `color`  | string   | Any CSS color.                                    |
| `stacks` | string[] | App ids, in start order.                          |

Installing the store links every app listed here. The order matters for commands that address
several stacks: `up` and `start` go through them in order, `down` and `stop` in reverse, so a
reverse proxy listed first comes up first and goes down last. Other commands run in parallel.

### `shared`

Default `[]`. Files under `store/` that are not apps but that stacks reference, such as a Compose
fragment declaring common networks. They are linked into `app-installed/` next to the apps, so a
relative path from an app's `compose.yml` keeps resolving.

### `widgets`

Default: a clock and Docker stats in column 1, Frigate events in column 3. The dashboard, in
declaration order. Every widget takes a `type` and a `column` (`1`, `2` or `3`); the rest depends
on the type. See [Widgets](widgets.md).

### `registryThrottling`

Default `100`. Pause between two registry calls in the image update check, in milliseconds.
Docker Hub and ghcr.io rate-limit bursts; raise this if the check comes back throttled.

### `backups`

Default `[]`. The apps whose data folder Hangar archives into a zip, one entry per app. Each
entry is backed up on its schedule, and by hand from the app's page (**Sauvegardes → Sauvegarder
maintenant**), which also lists the archives to download or delete.

```yaml
backups:
  - app: immich
    schedule: "0 3 * * *" # every night at 3:00
    keep: 14
    stop: true
    path: immich/library
    include: ["**"]
    exclude: ["**/thumbs/**", "**/encoded-video/**"]
```

| Field      | Type     | Default  | Description                                                                         |
| ---------- | -------- | -------- | ----------------------------------------------------------------------------------- |
| `app`      | string   | —        | The app id. Each app appears once.                                                  |
| `schedule` | string   | none     | A cron expression. Without one, the app is only backed up by hand.                  |
| `keep`     | integer  | `7`      | How many archives to keep: the oldest go once a new one is written.                 |
| `stop`     | boolean  | `false`  | Stop the running services while their files are read, then start them again.        |
| `path`     | string   | `<app>`  | The folder to back up, under `<data>/app-data/`. It may not climb out of it.        |
| `include`  | string[] | `["**"]` | Globs of the files to archive, relative to `path`.                                  |
| `exclude`  | string[] | `[]`     | Globs of the files and folders to leave out; an excluded folder is not walked into. |

The globs match dotfiles too (`.config/`, `.local/`): `**` is everything. Symbolic links are left
out, never followed; the run's report in **Settings → Jobs** counts them.

The archives are kept in `<data>/app-backups/<app>/`, named after the time they were started
(`2026-10-18T03-30-00-000Z.zip`, in UTC). The ones made by hand count towards `keep` like the
others. They sit on the same disk as the data they copy: mind `keep` against the free space.

**Live data.** With `stop: false` the files are read while the app writes them: a database copied
that way can come back inconsistent. Set `stop: true` for an app with a database, or exclude its
files and back them up with the database's own dump. With `stop: true`, only the services running
when the backup starts are stopped, and they are started again whatever the outcome; a service
that does not start again gets a notification of its own. Hangar refuses to stop the app it runs
in, which it recognises by its hostname, the short container id Docker gives it: on the host
network or with a `hostname:` of its own it cannot, so leave `stop` off for its own app.

**Schedules.** A schedule follows the time zone of the Hangar container (`TZ`). A run is never
retried and is aborted after 6 hours; a failed one is notified. Saving `hangar.yml` from
**Settings → Configuration**, or updating the store from **Settings → Store**, applies the new
schedules at once. A `store install` from the [CLI](cli.md) runs in another process: the server only
sees its schedules once restarted.

**Restoring.** An archive keeps the path of the folder under `app-data/`, so it unzips in place.
Stop the app first; zip keeps no owner, so give the files back to the app's user afterwards:

```bash
hangar store immich stop
unzip -o immich-2026-10-18T03-00-00-000Z.zip -d <data>/app-data
chown -R 1000:1000 <data>/app-data/immich/library
hangar store immich start
```

### `users`

Default `[]`. Who may sign in: Hangar has no sign-up page, and these users alone sign in. There are no roles: a user
signed in may do everything. Hangar 1.x ignores the field and keeps its own account (see
[Upgrading from 1.x](upgrading.md#the-users)).

```yaml
users:
  - name: Thomas
    email: thomas@example.com
    passwordHash: "$argon2id$v=19$m=19456,t=2,p=1$…"
    tokenHash: "3f2a…" # the SHA-256 of a token, which an agent signs in with
  - name: Ana
    email: ana@example.com # signs in through the identity provider, by a verified email
  - name: Bo
    email: bo@example.com
    oidcSubject: "248289761001" # signs in through the identity provider, by this subject alone
```

| Field          | Type   | Default | Description                                                                                                       |
| -------------- | ------ | ------- | ----------------------------------------------------------------------------------------------------------------- |
| `name`         | string | —       | The name the page shows, which names the user's `<NAME>_PASSWORD_HASH` and `<NAME>_TOKEN_HASH` too.               |
| `email`        | string | —       | The email the user signs in with, whatever its case. Each email appears once.                                     |
| `passwordHash` | string | none    | The argon2id hash `hangar user hash` prints. It wins over `<NAME>_PASSWORD_HASH`.                                 |
| `oidcSubject`  | string | none    | The subject (`sub`) the identity provider gives the user. Each subject appears once.                              |
| `tokenHash`    | string | none    | The SHA-256 of the user's token, 64 hexadecimal digits. Each hash appears once. It wins over `<NAME>_TOKEN_HASH`. |

`hangar user hash` asks the password twice and prints its hash. A password is 8 to 128 characters long, and its hash
argon2id with the costs `hangar user hash` gives every hash (`m=19456,t=2,p=1`): a hash of other costs is refused, so
that a sign-in takes as long for every user, and for an email that is no user's.

The hash goes in one of two places:

- **Hangar's own environment**, as `<NAME>_PASSWORD_HASH`, which keeps it out of the store. `<NAME>` is the user's
  `name` in upper case, with each character that is not an ASCII letter or digit written `_`: `Thomas` gives
  `THOMAS_PASSWORD_HASH`, `Ana Maria` gives `ANA_MARIA_PASSWORD_HASH`, `Zoé` gives `ZO__PASSWORD_HASH`. Write it in
  the `.env` beside Hangar's `compose.yml`, not in the store's `.env.global`, single-quoted, as compose reads a `$`
  in a value as a variable, and pass it to Hangar's container (see
  [getting started](getting-started.md#a-users-password-hash)), with `env_file` for a name that starts with a digit,
  whose variable compose cannot interpolate. Renaming the user changes their variable: the old one is no longer
  read, their sessions end, and no password signs them in until Hangar starts with the new one.

  ```sh
  THOMAS_PASSWORD_HASH='$argon2id$v=19$m=19456,t=2,p=1$…'
  ```

  Or the hash goes in a Docker secret, a file under `/run/secrets` that `<NAME>_PASSWORD_HASH_FILE` names, as
  `THOMAS_PASSWORD_HASH_FILE=/run/secrets/thomas_password_hash`. The file holds the hash alone, unquoted, and the
  whitespace around it is left out. It keeps the hash out of the `.env` and out of `docker inspect` (see
  [getting started](getting-started.md#from-a-docker-secret)). Set either the variable or its `_FILE`, not both.

- **`passwordHash`**, quoted, in the file. It wins over the environment: when the file gives a hash, the
  environment's is not read for that user. The store is a git repository, so every hash written there stays in its
  history, where it can be attacked offline: keep the store private.

With neither, no password signs the user in, and the identity provider alone may. The environment, and the file each
`_FILE` names, are read when Hangar starts: restart Hangar after changing one. The users of `hangar.yml` are checked at
each sign-in and each request, against the users Hangar keeps.

A hash of the environment is checked as the file's is. While one that a user takes is wrong, the server signs
nobody in, and its log names the variable, and the file for a `_FILE` that cannot be read or holds no hash. So too
when two users with no `passwordHash` have names that give the same variable, and the environment sets it: give one of
them a `passwordHash`, or another name. A token's hash in the environment follows the same rules, below.

The identity provider, when the server has one (see [development](development.md#signing-in)),
signs in only a user this list references: the one whose `oidcSubject` is the subject it gives,
or else one with no `oidcSubject` whose `email` it gives as verified. Anyone else is sent back to
the sign-in page, which says so. A user with an `oidcSubject` signs in by it alone, so that a
provider where anyone can claim an email cannot sign in as them.

An agent signs in with a user's token rather than a session: it sends `Authorization: Bearer <token>`, and the server
takes the request as the user's whose `tokenHash` is the token's SHA-256, on every route a session reaches but
`/api/auth/session`. `hangar user token` prints a new token and its hash. The token itself is kept nowhere in Hangar. A
`tokenHash` that is not 64 hexadecimal digits, or that another user has too, is a mistake among the users, as an email
listed twice is. Removing the `tokenHash`, or the user, refuses the token once Hangar reads the file again, with no
restart, as long as the users still parse: an edit that also leaves a mistake among them keeps the last whole list,
and the old token with it, until the file is fixed. A token changed leaves the user's sessions open.

The token's hash can also stay out of the store, in Hangar's own environment, as the password's hash can:
`<NAME>_TOKEN_HASH`, `<NAME>` written as for `<NAME>_PASSWORD_HASH`, or a Docker secret that `<NAME>_TOKEN_HASH_FILE`
names, as `THOMAS_TOKEN_HASH_FILE=/run/secrets/thomas_token_hash`. It needs no quotes, as it holds no `$`. A
`tokenHash` in the file wins over it. The rules are the password's: the variable or its `_FILE`, not both, read when
Hangar starts, so that a new or removed one takes a restart; one that is wrong signs nobody in, and so does one that
is another user's too, from the file or the environment, the log naming the variable. Removing or renaming the user
in `hangar.yml` refuses the token with no restart, and a user of that name added later takes the variable again.

```sh
THOMAS_TOKEN_HASH=3f2a…
```

Hangar keeps the users in memory, and reads `hangar.yml` again when it changes: at once when you save it in
**Settings → Configuration**, and about 100 ms after it is written by hand, by git or by a store installed with the
CLI, which Hangar watches. A user added can then sign in, and one removed, or whose password's hash or `oidcSubject`
changed, is signed out at their next request, wherever the hash comes from; a token removed is refused. A change
Hangar does not see is read at the next save, store sync or restart: sync the store to revoke a token or a user at
once. Hangar may not see a change that is written through another mount of the data directory than its own, as
`/mnt/cache/...` or `/mnt/diskN/...` on Unraid while Hangar mounts `/mnt/user/...`, or on a network mount that sends
no inotify events, or when the host has no inotify instance left, which Hangar's log says once at its start.

Hangar reads the file whole or not at all. While it is not there or empty, as git leaves it in a pull and an editor as
it saves, or while it does not parse, Hangar keeps the last whole file it read, and every page, cron and backup uses
it: a pull signs nobody out. The users are read apart from the rest of the file, so a mistake among them never stops
the CLI, compose or the editor. While it is there, the last whole list of users stands, and the log says which field
is at fault: a user removed in the same edit as the mistake keeps their access until the file is fixed. Only a server
that has read no whole list since it started signs nobody in. A file deleted while Hangar runs leaves the last whole
one in use until it is back, or Hangar restarts. `.env.global` is read the same way. An app whose `compose.yml` is not
there or does not load is left out of the store's pages, the other apps shown as they are, and its uninstall goes by
its link alone, as compose cannot read it.
**Settings → Configuration** checks them too, and refuses to save a file with a user
wrong, naming the field: saved from the page, the file would sign out everyone, the one who would
fix it included.
