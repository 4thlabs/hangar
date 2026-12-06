# Getting started

Hangar ships as one container image, `ghcr.io/4thlabs/hangar`, built for `linux/amd64` and
`linux/arm64`. It drives the host's Docker daemon through its socket, so the stacks it starts are
ordinary containers on the host, next to Hangar rather than inside it.

## Requirements

- A Linux host with Docker Engine and the Compose plugin.
- A git repository holding your stacks — the [store](store.md). Hangar clones it over HTTPS, so a
  private repository needs its credentials in the URL.
- A domain, if you want the dashboard to link to your apps: Hangar assumes each app is served at
  `<container>.<DOMAIN>`, as a Traefik `traefik.enable=true` label gives you by default.

## Run the container

A minimal `compose.yml`:

```yaml
services:
  hangar:
    image: ghcr.io/4thlabs/hangar:latest
    container_name: hangar
    environment:
      - PUID=${PUID:-1000}
      - PGID=${PGID:-1000}
      - DOMAIN=${DOMAIN:?required}
      - HANGAR_DATA_DIR=${PWD}/.data
      - HANGAR_STORE_URL=${HANGAR_STORE_URL:?required}
      - HANGAR_URL=${HANGAR_URL:?required}
      - HANGAR_SECRET=${HANGAR_SECRET:?required}
    volumes:
      - ${PWD}/.data:/app/data
      - ${PWD}/.data:${PWD}/.data
      - /var/run/docker.sock:/var/run/docker.sock
    ports:
      - 3010:3010
    # Longer than the stop of your largest app: see below.
    stop_grace_period: 2m
```

Add the networks your widgets need to reach their services on, and the labels of your reverse
proxy (see [below](#behind-a-reverse-proxy)).

> [!IMPORTANT]
> The data directory is mounted **twice, the second time at the same path as on the host**.
> Hangar asks the host's daemon to run `docker compose` on files inside it, and the daemon
> resolves every relative bind mount in those files against host paths. Mounting the directory
> at an identical path, and pointing `HANGAR_DATA_DIR` at it, is what makes a path Hangar sees
> the same path the daemon sees.

Create a `.env` beside it, which compose reads for the `${…}` of the file:

```sh
DOMAIN=example.com
HANGAR_STORE_URL=https://github.com/you/your-hangar-store.git
HANGAR_URL=http://192.168.1.10:3010   # the address you open Hangar at, exactly: https://hangar.example.com behind a proxy
HANGAR_SECRET=CHANGE-ME               # what `openssl rand -base64 32` prints
```

Then:

```bash
docker compose up -d
```

On start, the entrypoint starts the server on port `3010`. A health check polls `/api/health` every 30 seconds.

> [!NOTE]
> `stop_grace_period` gives Hangar the time to finish what it must not leave halfway when it stops. A backup that runs
> stops its app's services, and Hangar starts them again before it exits, even when it is stopped meanwhile. Docker's
> default, 10 seconds, may kill Hangar before, and leave the app down. Give it more than a `docker compose stop` and
> a `start` of your largest app take.

## Environment variables

| Variable                    | Required | Description                                                                                                       |
| --------------------------- | :------: | ----------------------------------------------------------------------------------------------------------------- |
| `HANGAR_STORE_URL`          |    ✓     | Git URL of your store. Cloned into `app-store/` on first install, then fast-forwarded.                            |
| `DOMAIN`                    |    ✓     | Base domain of your apps. A widget links to `https://<container>.<DOMAIN>` unless told otherwise.                 |
| `HANGAR_DATA_DIR`           |    ✓     | The data directory. The image defaults to `/app/data`; set it to the host path, as above.                         |
| `HANGAR_URL`                |    ✓     | The URL you open Hangar at, an origin alone: `https://hangar.example.com`. See below.                             |
| `HANGAR_SECRET`             |    ✓     | At least 32 bytes, which sign the session cookies. Generate one with `openssl rand -base64 32`.                   |
| `<VARIABLE>_FILE`           |          | The file of a secret, as a Docker secret, in place of the secret's variable: see [below](#secrets-in-files).      |
| `<NAME>_PASSWORD_HASH`      |          | The [password's hash](#a-users-password-hash) of a user of `hangar.yml`.                                          |
| `<NAME>_PASSWORD_HASH_FILE` |          | The file that holds it instead, as a Docker secret: see [below](#from-a-docker-secret).                           |
| `<NAME>_TOKEN_HASH`         |          | The [token's hash](#agents-mcp) of a user of `hangar.yml`, which an agent signs in with.                          |
| `<NAME>_TOKEN_HASH_FILE`    |          | The file that holds it instead, as a Docker secret.                                                               |
| `HANGAR_OIDC_ISSUER`        |          | An OpenID Connect provider users may sign in with, as [the store](store.md#users) describes.                      |
| `HANGAR_OIDC_CLIENT_ID`     |          | The client the provider knows Hangar as. Required with `HANGAR_OIDC_ISSUER`.                                      |
| `HANGAR_OIDC_CLIENT_SECRET` |          | The client's secret, for a confidential client.                                                                   |
| `HANGAR_OIDC_REDIRECT_URL`  |          | Where the provider sends the browser back: `$HANGAR_URL/api/auth/oidc/callback` by default.                       |
| `GITHUB_TOKEN`              |          | Raises the GitHub API rate limit for the [GitHub releases widget](widgets.md#github-releases).                    |
| `FINNHUB_API_KEY`           |          | The Finnhub API key the [stock prices widget](widgets.md#stock-prices) needs.                                     |
| `HANGAR_SSH_HOST`           |          | The host the [header's terminal](#terminal-on-the-host) signs in to over SSH.                                     |
| `HANGAR_SSH_USER`           |          | The account it signs in as. The terminal needs both this and `HANGAR_SSH_HOST`.                                   |
| `HANGAR_SSH_PORT`           |          | The SSH port, `22` by default.                                                                                    |
| `PUID` / `PGID`             |          | User and group id (default `1000`), inherited by the stacks' compose environment.                                 |
| `TZ`                        |          | The time zone the jobs' schedules are read in, as `Europe/Paris`: UTC without it.                                 |
| `HOST` / `PORT`             |          | Where the server listens, `0.0.0.0` and `3010` by default. A `HOST` must cover `127.0.0.1`, for the health check. |

Every variable is validated at startup: a missing or malformed one stops the server, and its log names every variable
at fault, rather than surfacing later as a broken page. `<NAME>_PASSWORD_HASH`, `<NAME>_TOKEN_HASH` and their `_FILE`
are the exception: a hash is checked when a user takes it, a wrong one signs nobody in, and one that no user takes is
never refused.

`HANGAR_URL` must be the address the browser shows: a sign-in or a change sent from another origin is refused. Over
`https`, the session cookie is `Secure`. Over plain `http`, it is not, so keep such an install on a trusted network.

The image's health check calls `http://127.0.0.1:$PORT/api/health`, inside the container. A `HOST` of your own must
listen on the loopback too, as `0.0.0.0` does, or the container is reported unhealthy.

These are Hangar's own variables. The variables your **stacks** need live in `.env.global`,
described below.

### Secrets in files

`HANGAR_SECRET`, `HANGAR_OIDC_CLIENT_SECRET`, `GITHUB_TOKEN` and `FINNHUB_API_KEY` can stay out of the `.env` and out
of `docker inspect`, in [Docker secrets](https://docs.docker.com/compose/how-tos/use-secrets/): files that compose
mounts under `/run/secrets`. The variable's name with `_FILE` at its end names the file, as `HANGAR_SECRET_FILE`, as
the official images read `POSTGRES_PASSWORD_FILE`. The file holds the value alone. The whitespace around it, as the
newline at its end, is left out, while a variable's value is taken as it is written: a value with blanks around it
changes when it moves into a file.

```bash
mkdir -p secrets
openssl rand -base64 32 > secrets/hangar_secret
chmod 600 secrets/hangar_secret
```

```yaml
services:
  hangar:
    environment:
      # …the variables above, without HANGAR_SECRET
      - HANGAR_SECRET_FILE=/run/secrets/hangar_secret
    secrets:
      - hangar_secret

secrets:
  hangar_secret:
    file: ./secrets/hangar_secret
```

Hangar reads the file once, when it starts: restart Hangar after changing it, with `docker compose restart hangar`.
An empty file is not set, as an empty variable is not, and an empty `HANGAR_SECRET_FILE` stops the server, its log
saying the file is empty. A file that cannot be read, that is no regular file or that is larger than 4 KiB stops the
server, and the log names the variable and the file, never their content. Set either the variable or its `_FILE`:
both set stop the server, and the log says to keep one. `HANGAR_OIDC_CLIENT_SECRET_FILE` is read even without
`HANGAR_OIDC_ISSUER`, so that the log names every variable at fault at once. A user's password hash takes a `_FILE`
too, by its own rules ([below](#from-a-docker-secret)).

A value read from a file is Hangar's alone: it is not in Hangar's environment, which the stacks' `docker compose`
inherits. A stack whose compose file interpolates `${GITHUB_TOKEN}` from Hangar's environment no longer gets it once
the token moves into a file: put the value the stack needs in `.env.global`.

## The data directory

Everything Hangar keeps sits under `HANGAR_DATA_DIR`:

```
.data/
├── .env.global                 # variables shared by every stack, plus timestamped .bak copies
├── app-store/                  # the clone of your store
│   ├── config/hangar.yml
│   └── store/<app>/compose.yml
├── app-installed/              # one symlink per installed app, plus the shared files
│   └── <app> -> ../app-store/store/<app>
├── app-data/                   # APP_DATA_DIR: where stacks keep their volumes
│   └── hangar/
│       ├── notifications.json  # Hangar's last 100 notifications
│       └── ssh/                # the host terminal's imported key, and the host keys it trusts
└── app-backups/                # the backups of each app, one folder per app
```

Hangar has no database: its users are in `hangar.yml`, and its job history in memory. An install upgraded from 1.x
may still hold `app-data/hangar/hangar.db`, which Hangar no longer reads (see [Upgrading from 1.x](upgrading.md)).

Installing an app is creating its symlink in `app-installed/`; uninstalling stops the stack, then
removes the link. The store clone itself is never touched by an install.

## First launch

1. **List the users.** In your store's `hangar.yml`, add each user under `users`, with a name and an email (see
   [the store](store.md#users)), and push. Hangar has no sign-up page: only these users sign in.
2. **Give them a password.** `hangar user hash` prints a password's hash. Before the first start, run it from the
   image:

   ```bash
   docker run --rm -it --entrypoint hangar ghcr.io/4thlabs/hangar:latest user hash
   ```

   Put each hash in Hangar's `.env`, and its line in `compose.yml`, as [below](#a-users-password-hash), then start
   Hangar, or recreate its container.

3. **Install the store.** Users sign in once Hangar has read `hangar.yml`, so the first install runs from the CLI:

   ```bash
   docker exec hangar hangar store install
   ```

   It clones `HANGAR_STORE_URL`, links every app `hangar.yml` lists, and creates `.env.global`. Later, **Settings →
   Store → Update** pulls the store's latest commit and does the same. Hangar watches the store's files, so the
   users and the backups `hangar.yml` schedules are read within moments of the install, with no restart.

4. **Sign in.** Open the address you put in `HANGAR_URL`, and sign in with a user's email and password. Hangar
   refuses a sign-in from any other origin, so `HANGAR_URL` must be that exact origin: `http://<host>:3010` without a
   proxy, the proxy's `https://` address behind one.
5. **Fill in the environment.** **Settings → Environment** lists every `APP_*` and `<APP>_*` variable the installed
   stacks reference and that has no value yet. `APP_DATA_DIR` is filled in for you.
6. **Start your apps.** On **Apps**, select stacks and bring them up.

> [!WARNING]
> There are no roles: a user signed in can run `docker compose` on your host. Keep Hangar on a trusted network or
> behind an authenticating proxy, and list only the people you trust.

## A user's password hash

Hangar signs in the users of `hangar.yml` (see [the store](store.md#users)). A user's password hash can
stay out of the store, in Hangar's own `.env`, beside its `compose.yml`, not in the store's `.env.global`. Its
variable is `<NAME>_PASSWORD_HASH`, where `<NAME>` is the user's `name` in upper case, with each character that is
not an ASCII letter or digit written `_`: `Thomas` gives `THOMAS_PASSWORD_HASH`, `Ana Maria` gives
`ANA_MARIA_PASSWORD_HASH`. `hangar user hash` prints the hash. Write it single-quoted: compose reads a `$` in a
`.env` value as a variable, and an unquoted hash would reach Hangar cut to pieces.

```sh
<NAME>_PASSWORD_HASH='$argon2id$v=19$m=19456,t=2,p=1$…'
```

Then pass it to Hangar's container with a line of its own under `environment:`, one per user, the user's variable in
place of `<NAME>_PASSWORD_HASH`, and recreate the container:

```yaml
services:
  hangar:
    environment:
      # …the variables above
      - <NAME>_PASSWORD_HASH=${<NAME>_PASSWORD_HASH}
```

A name that starts with a digit, as `2pac`, gives a variable compose cannot interpolate (`2PAC_PASSWORD_HASH`): pass
it with `env_file`.

Hangar reads it when it starts. A `passwordHash` in `hangar.yml` wins over it. A hash that is wrong signs nobody in
until it is fixed, and the server's log names its variable.

### From a Docker secret

The hash can stay out of the `.env` too, and out of `docker inspect`, in a [Docker
secret](https://docs.docker.com/compose/how-tos/use-secrets/): a file that compose mounts under `/run/secrets`.
`<NAME>_PASSWORD_HASH_FILE` names that file, as the official images read `POSTGRES_PASSWORD_FILE`. The file holds the
hash alone, unquoted: compose does not read a file's `$`. The whitespace around it, as the newline at its end, is left
out.

```bash
mkdir -p secrets
read -rs -p 'Password: ' password && echo
printf '%s\n' "$password" | docker run --rm -i --entrypoint hangar ghcr.io/4thlabs/hangar:latest user hash \
  > secrets/ana_password_hash
unset password
chmod 600 secrets/ana_password_hash
```

The password goes in through a pipe, and the container gets no `-t`: on a terminal, `user hash` would ask for it on
that terminal, and its prompts would end up in the file beside the hash.

```yaml
services:
  hangar:
    environment:
      # …the variables above
      - ANA_PASSWORD_HASH_FILE=/run/secrets/ana_password_hash
    secrets:
      - ana_password_hash

secrets:
  ana_password_hash:
    file: ./secrets/ana_password_hash
```

The line holds a path, which compose does not interpolate, so a name that starts with a digit needs no `env_file`.

Hangar reads the file once, when it starts: restart Hangar after changing it, with `docker compose restart hangar`.
A user's `passwordHash` in `hangar.yml` still wins over the file. An empty file is not set, as an empty variable is
not. A file that cannot be read, that is no regular file or larger than 4 KiB, or that holds no hash, signs nobody in,
as a wrong hash does, and the log names the variable and the file, never their content. Set either
`<NAME>_PASSWORD_HASH` or `<NAME>_PASSWORD_HASH_FILE`: both set sign nobody in, and the log says to keep one.

## Agents (MCP)

Hangar serves its features as MCP tools at `/mcp`, over streamable HTTP, so that an agent such as Claude Code operates
the host: the store, the apps, Docker, the swarm, the jobs and the backups. An agent signs in as a user of
`hangar.yml`, with that user's token, and may then do what the user may do. `hangar user token` prints a new token,
once, and its hash:

```bash
docker run --rm --entrypoint hangar ghcr.io/4thlabs/hangar:latest user token
```

```text
token: hgr_…
tokenHash: 3f2a…
```

Put the hash under the user in `hangar.yml`, as their `tokenHash` (see [the store](store.md#users)), and keep the
token for the agent: Hangar keeps it nowhere, and nothing prints it again. Hangar keeps the users in memory, and reads
`hangar.yml` again when it changes: at once when you save it in Hangar, and about 100 ms after it is written by hand, by
git or by the CLI, which Hangar watches. A new `tokenHash` then replaces the old token, and removing it, or the user,
refuses the token from then on. A change Hangar does not see, as a file written through another mount of the data
directory than Hangar's, is read at the next save, store sync or restart: sync the store to revoke a token at once. An
edit that also leaves a mistake among the users keeps the last whole list, and the old token with it, until the file
is fixed.

Or keep the hash out of the store, in Hangar's own `.env`, as `<NAME>_TOKEN_HASH`, `<NAME>` written as in
[A user's password hash](#a-users-password-hash), and pass it to Hangar's container under `environment:`. It holds no
`$`, so it needs no quotes:

```sh
ANA_TOKEN_HASH=3f2a…
```

```yaml
services:
  hangar:
    environment:
      # …the variables above
      - ANA_TOKEN_HASH=${ANA_TOKEN_HASH}
```

Or in a Docker secret, as [the password's hash](#from-a-docker-secret), that `<NAME>_TOKEN_HASH_FILE` names:

```bash
mkdir -p secrets
printf '%s\n' 3f2a… > secrets/ana_token_hash
chmod 600 secrets/ana_token_hash
```

```yaml
services:
  hangar:
    environment:
      - ANA_TOKEN_HASH_FILE=/run/secrets/ana_token_hash
    secrets:
      - ana_token_hash

secrets:
  ana_token_hash:
    file: ./secrets/ana_token_hash
```

The password's rules hold. Hangar reads the variable, or the file, when it starts: recreate the container after
changing it, with `docker compose up -d`, or restart it for a file, with `docker compose restart hangar`. A `tokenHash`
in `hangar.yml` wins over it. Set the variable or its `_FILE`, not both. One that is wrong, or that is another user's
too, signs nobody in, and the log names the variable. Removing the user from `hangar.yml`, or renaming them, refuses
the token with no restart.

Give the token to Claude Code in a variable rather than in its configuration: set `HANGAR_TOKEN` in the environment
Claude Code starts in, and add Hangar as a server. The single quotes keep `${HANGAR_TOKEN}` as it is, for Claude Code
to read when it connects. With the variable not set, `claude mcp list` and `/mcp` warn of it, as
`Missing environment variables: HANGAR_TOKEN`:

```bash
claude mcp add --transport http hangar https://hangar.example.com/mcp --header 'Authorization: Bearer ${HANGAR_TOKEN}'
```

Or in a project's `.mcp.json`:

```json
{
  "mcpServers": {
    "hangar": {
      "type": "http",
      "url": "https://hangar.example.com/mcp",
      "headers": {
        "Authorization": "Bearer ${HANGAR_TOKEN}"
      }
    }
  }
}
```

A few more rules:

- Over plain HTTP, the token crosses the network as it is, as the session cookie does: keep Hangar on a trusted
  network, or behind a proxy that serves it over HTTPS.
- A reverse proxy passes `/mcp` on to Hangar and does not buffer `text/event-stream`, which `/mcp` answers in, as
  [Behind a reverse proxy](#behind-a-reverse-proxy) says of the page's streams.
- A proxy that authenticates its users, by forward-auth as Authelia or Authentik, would stop the agent at its own
  sign-in: exempt `/mcp` from it, or have it pass `Authorization` on to Hangar.
- Hangar has no OAuth: the MCP authorization spec says a server should offer it, and Hangar takes a token instead. An
  agent that signs in by OAuth alone, as the web connectors of Claude.ai and ChatGPT, cannot connect.
- With an agent, keep the users' password hashes in Hangar's environment, as `<NAME>_PASSWORD_HASH` (see
  [A user's password hash](#a-users-password-hash)), rather than as `passwordHash` in `hangar.yml`: the tool
  `config_read` gives an agent the file as it is written.

## Terminal on the host

> [!NOTE]
> Hangar 2.0 has no terminal yet: the host's and the containers' come back with #182, as this section describes them.
> Until then, use `ssh` and `docker exec -it <container> sh`. Hangar already reads `HANGAR_SSH_*`, and keeps the key
> and the host keys of `app-data/hangar/ssh/`.

The terminal button in the header, beside the notifications, opens a shell on the host, over SSH:
Hangar runs in a container, so a shell of its own would be the container's. Name the account in
`.env`, then recreate Hangar's container:

```sh
HANGAR_SSH_USER="you"
# HANGAR_SSH_HOST="host.docker.internal"
# HANGAR_SSH_PORT="22"
```

The host defaults to `host.docker.internal`, which `compose.yml` maps to the machine Docker runs on
(`extra_hosts: host-gateway`), provided its `sshd` listens on the Docker bridge too (the default
`ListenAddress` covers every interface). Any other address works.

The terminal signs in the way `ssh` does, asking in the terminal itself:

- **A key**, when you imported one with **Clé SSH**: the private key of a pair the account's
  `~/.ssh/authorized_keys` lists. Hangar keeps it in `app-data/hangar/ssh/id_key`, readable by
  its owner only. A key with a passphrase asks for it at each connection.
- **The password** otherwise, or when the host refuses the key: three tries, as `ssh` gives.
  Hosts that only take `keyboard-interactive` work too, a one-time code included. What you type
  there is never stored nor logged.

On the first connection, Hangar records the host's key in `app-data/hangar/ssh/known_hosts` and
refuses a different one afterwards, as `ssh` does; **Clé SSH** shows its fingerprint. Once the host
is reinstalled, delete its line from that file.

The shell stays open when you close its window, change pages or reload, as an SSH session in
`tmux` would: reopening it, from the same tab or another one, finds it with its latest output. It
ends with `exit`, after an hour without a keystroke or output, or when you sign out of Hangar. A
container's shell, in contrast, ends when its sheet closes, or with its **Fermer la session** button.

> [!WARNING]
> Like the container terminals, the host terminal is open to every signed-in user: Hangar has no roles.
> Without an imported key, only someone who knows the account's password gets a shell; with one,
> anyone signed in to Hangar does.

## Background jobs

Hangar runs its jobs itself, from the start of its server, in the time zone of `TZ`:

| Job                | Schedule       | What it does                                                                                      |
| ------------------ | -------------- | ------------------------------------------------------------------------------------------------- |
| Image check        | `17 */4 * * *` | Asks each registry for the digest of every image the installed apps run, and notifies on updates. |
| Update of the apps | `47 4 * * *`   | Pulls and recreates every app whose registry serves a newer image, then notifies with the result. |
| Backup of an app   | its `schedule` | Archives the app's data, for each app [`backups`](store.md#backups) gives a schedule.             |

The image check also runs once when the server starts. Every job can be run by hand from **Settings → Jobs**, which
shows the last 50 runs since the server started: the history is kept in memory, and starts empty after a restart. The
first two run off the hour on purpose: registries rate-limit the burst of crons that fire at `:00`. If they still
throttle you, raise [`registryThrottling`](store.md#registrythrottling) in `hangar.yml`.

## Behind a reverse proxy

Hangar compresses its own answers, the page's assets included, as the browser accepts, so the proxy needs no
compression of its own. With Traefik, the router alone:

```yaml
labels:
  - traefik.enable=true
```

A proxy that compresses everything must leave out two kinds of answers. One is `text/event-stream`: compose output,
logs and stats are streamed as server-sent events, and a buffering proxy would deliver them all at once at the end.
The other is `application/zip`: a backup gzipped again would download without its size. Traefik's own list leaves
archives out, but a list of yours replaces it:

```yaml
labels:
  - traefik.enable=true
  - traefik.http.routers.hangar.middlewares=hangar-compress
  - traefik.http.middlewares.hangar-compress.compress.excludedcontenttypes=text/event-stream,application/zip
```

## Updating Hangar

Each `v*` tag publishes `X.Y.Z`, `X.Y` and `latest`. `edge` follows `main`: it is rebuilt on every
merged pull request, ahead of any release, and may break. Pin the tag you want, then:

```bash
docker compose pull
docker compose up -d
```

Or from Hangar itself: **Settings → Hangar → Update Hangar** pulls the image of the tag in your `compose.yml` and,
when it changed, recreates Hangar's container. The other services of
the file are left alone. A `hangar-self-update` container runs the two commands above, since
Hangar cannot recreate the container it runs in. It stays once done, until the next update, so
`docker logs hangar-self-update` shows how the last one went.

The page waits for the update with a spinner, and reloads by itself, on whatever page you are, once the new Hangar
answers, then says Hangar was updated. When the registry has no newer image, it says Hangar is up to date, and nothing
restarts. When the pull or the restart fails, it says so: Hangar keeps running as it was. If the update has not ended a
minute after it started, the page stops waiting and offers to reload: `docker logs hangar-self-update` tells why. The
first update to the version that brings this wait still shows the old message, as the page that starts it is the old
one.

That container runs Compose in your `compose.yml`'s folder as you would by hand, but with no environment of its own:
the `.env` next to `compose.yml` must hold every `${…}` the file uses, as it is when you update. A value your shell
exports, or that a systemd `EnvironmentFile` gives, is not seen, and the update would recreate Hangar without it.

An upgrade from 1.x changes the accounts, two variables and the compose file first: see
[Upgrading from 1.x](upgrading.md).
