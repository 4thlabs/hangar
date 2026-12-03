# Upgrading from 1.x

Hangar 2.0 runs a new server, written in Rust, in place of the Waku version of 1.x. It works on the same data
directory, the same store and the same `.env.global`. A few things change around it: the accounts, two variables, the
database and the compose file. This page lists them, then gives the steps.

## What an install keeps

Everything under the data directory but the database:

- **The store**, `app-store/`, with its `hangar.yml`: categories, widgets, backups and registry settings read as before.
- **The installed apps**, the links in `app-installed/`, and their data in `app-data/`. The apps keep running during
  the upgrade: Hangar starts and stops them, but they do not run inside it.
- **`.env.global`** and its `.bak` copies.
- **The backups**, `app-backups/`, which the backups page lists and restores as before.
- **The host terminal's key and known hosts**, in `app-data/hangar/ssh/`, for when the terminals come back (see
  [below](#no-terminals-yet)).

## What starts empty

- **Notifications.** 2.0 keeps the last 100 in `app-data/hangar/notifications.json`. Those of 1.x stay in its
  database, which 2.0 does not read.
- **The job history.** **Settings → Jobs** lists the runs since the server started: 2.0 keeps the last 50 in memory,
  and starts with none after every restart. The jobs themselves run on their schedules as before.
- **Sessions.** Everyone signs in again.

## The users

1.x had one account, created on the sign-up page and kept in its database. 2.0 has no sign-up page: the users are
listed in the store's `hangar.yml`, under `users`, and 1.x's account is not carried over.

```yaml
users:
  - name: Thomas
    email: thomas@example.com
```

Each user signs in with their email and a password whose hash Hangar knows. `hangar user hash` asks the password twice
and prints the hash. The hash goes in one of two places:

- **Hangar's own `.env`**, beside its `compose.yml`, as `<NAME>_PASSWORD_HASH`: `Thomas` gives `THOMAS_PASSWORD_HASH`.
  Write it single-quoted, as compose reads a `$` in a value as a variable. It reaches Hangar through a line of its own
  under `environment:`, `- <NAME>_PASSWORD_HASH=${<NAME>_PASSWORD_HASH}`, one per user.

  ```sh
  <NAME>_PASSWORD_HASH='$argon2id$v=19$m=19456,t=2,p=1$…'
  ```

- **A Docker secret**, a file that `<NAME>_PASSWORD_HASH_FILE` names, as `/run/secrets/thomas_password_hash`. It
  keeps the hash out of the `.env` and out of `docker inspect`, and needs no quoting
  ([Getting started](getting-started.md#from-a-docker-secret)).
- **`hangar.yml`**, as the user's `passwordHash`, quoted. It wins over the environment, but it puts the hash in the
  store's repository.

[The store](store.md#users) gives every rule: how a name becomes its variable, the identity provider
(`HANGAR_OIDC_*`), and what happens to a hash that is wrong. 1.x ignores `users`, so you can add them to the store
before the upgrade.

## The variables

| 1.x                  | 2.0             | What changes                                                                            |
| -------------------- | --------------- | --------------------------------------------------------------------------------------- |
| `BETTER_AUTH_URL`    | `HANGAR_URL`    | Required. The URL you open Hangar at, an origin alone: `https://hangar.example.com`.    |
| `BETTER_AUTH_SECRET` | `HANGAR_SECRET` | Required. At least 32 bytes, which sign the session cookies: `openssl rand -base64 32`. |
| `HANGAR_DB_HOST`     | —               | Gone: there is no database.                                                             |

`HANGAR_URL` must be the address the browser shows. A sign-in or a change sent from another origin is refused. Over
`https`, the session cookie is `Secure`. Over plain `http`, it is not, so keep such an install on a trusted network.

The other variables keep their names and meanings: `HANGAR_DATA_DIR`, `HANGAR_STORE_URL`, `DOMAIN`, `PUID`, `PGID`,
`GITHUB_TOKEN`, `FINNHUB_API_KEY` and `HANGAR_SSH_*`. The server still listens on port `3010`.

## The compose file

Three changes in Hangar's service:

```yaml
services:
  hangar:
    image: ghcr.io/4thlabs/hangar:2.1.0
    environment:
      # …the other variables, as before
      - HANGAR_URL=${HANGAR_URL:?required} # was BETTER_AUTH_URL
      - HANGAR_SECRET=${HANGAR_SECRET:?required} # was BETTER_AUTH_SECRET
      - <NAME>_PASSWORD_HASH=${<NAME>_PASSWORD_HASH} # one line per user
    stop_grace_period: 2m
```

- **`HANGAR_URL` and `HANGAR_SECRET`** replace the two `BETTER_AUTH_*` lines, and `HANGAR_DB_HOST` goes if you set it.
  `HANGAR_SECRET_FILE` may name a Docker secret in place of `HANGAR_SECRET`
  ([Getting started](getting-started.md#secrets-in-files)). The file's value is trimmed of the blanks around it, and
  the variable's is not: a secret that holds blanks at its ends changes when it moves into a file, and signs everyone
  out.
- **The hashes** come through a line each under `environment:`, the user's variable in place of
  `<NAME>_PASSWORD_HASH`, or `<NAME>_PASSWORD_HASH_FILE` and the service's `secrets:` for a hash in a Docker secret.
- **`stop_grace_period: 2m`**: when Hangar stops during a backup, it starts the app's services again before it exits.
  Docker's default of 10 seconds may kill it first and leave the app down. Give it more than a `docker compose stop`
  and a `start` of your largest app take.

A healthcheck of your own on `/login` moves to `/api/health`. The image's own one already does.

## Steps

1. Add the users to `hangar.yml` in your store's repository, push, and pull the store from 1.x's **Paramètres →
   Store**. 1.x ignores them.
2. Print each user's hash, from the 2.0 image:

   ```bash
   docker run --rm -it --entrypoint hangar ghcr.io/4thlabs/hangar:2.1.0 user hash
   ```

3. In Hangar's `.env`, rename `BETTER_AUTH_URL` to `HANGAR_URL` and `BETTER_AUTH_SECRET` to `HANGAR_SECRET`, remove
   `HANGAR_DB_HOST`, and add each `<NAME>_PASSWORD_HASH`, unless it is in a Docker secret.
4. Change `compose.yml` as [above](#the-compose-file), with the image's new tag and a line per user.
5. Pull the image and recreate the container:

   ```bash
   docker compose pull
   docker compose up -d
   ```

   Keep every `${…}` of `compose.yml` in the `.env` beside it: **Update Hangar** runs compose from that folder with
   that `.env` alone, and does not see a value your shell exports.

6. If you did not pull the store in step 1, pull it now, so that Hangar reads the users you pushed:

   ```bash
   docker exec hangar hangar store install
   ```

7. Sign in. `docker logs hangar` says so when `hangar.yml` lists no users, or when a hash is wrong.

> [!WARNING]
> Do not use 1.x's **Mettre à jour Hangar** button for this upgrade. It recreates the container from `compose.yml` as
> it is. On the `latest` tag, it would start 2.0 without `HANGAR_URL` and `HANGAR_SECRET`, and 2.0 refuses to start
> without them. Change `.env` and `compose.yml` first, as above.

## The database

2.0 no longer reads `app-data/hangar/hangar.db`. It held 1.x's account, its sessions, its notifications and its job
history. Keep it until 2.0 runs as you want: it is what 1.x needs if you go back. Then delete it, with the `-wal` and
`-shm` files beside it if there are any.

To go back to 1.x, set the image to a 1.x tag and put the `BETTER_AUTH_*` variables back. 1.x reads its database
again. The notifications 2.0 filed stay in their own file, which 1.x does not read.

## No terminals yet

The terminals are not in 2.0 yet: the header's shell on the host and the containers' shells come back with #182.
Until then, use `docker exec -it <container> sh` and `ssh`. Hangar still reads `HANGAR_SSH_*`, and keeps the key you
imported and the hosts it trusts.

## The page

The page is in English only. The menus keep their places: **Paramètres** is **Settings**, and **Mettre à jour
Hangar** is **Update Hangar**.
