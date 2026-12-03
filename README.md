<div align="center">
  <img src="docs/images/icon.png" alt="Hangar" width="120" height="120" />

  <h1>Hangar</h1>

  <p><strong>Opinionated homelab management.</strong><br />
  Your Docker Compose stacks live in a git repository. Hangar installs them, runs them, keeps them up to date and puts them on one dashboard.</p>

  <p>
    <a href="https://github.com/4thlabs/hangar/actions/workflows/ci.yml"><img src="https://github.com/4thlabs/hangar/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI" /></a>
    <a href="https://github.com/4thlabs/hangar/pkgs/container/hangar"><img src="https://img.shields.io/badge/ghcr.io-4thlabs%2Fhangar-2496ED?logo=docker&logoColor=white" alt="Container image" /></a>
    <a href="https://github.com/4thlabs/hangar/releases/latest"><img src="https://img.shields.io/github/v/release/4thlabs/hangar?label=version&color=blue" alt="Version" /></a>
    <img src="https://img.shields.io/badge/Rust-000000?logo=rust&logoColor=white" alt="Rust" />
    <img src="https://img.shields.io/badge/TypeScript-3178C6?logo=typescript&logoColor=white" alt="TypeScript" />
    <img src="https://img.shields.io/badge/React-19-61DAFB?logo=react&logoColor=black" alt="React 19" />
    <img src="https://img.shields.io/badge/platforms-amd64%20%7C%20arm64-lightgrey" alt="amd64 | arm64" />
  </p>

  <p>
    <a href="docs/getting-started.md">Getting started</a> ·
    <a href="docs/upgrading.md">Upgrading from 1.x</a> ·
    <a href="docs/store.md">The store</a> ·
    <a href="docs/widgets.md">Widgets</a> ·
    <a href="docs/cli.md">CLI</a> ·
    <a href="docs/development.md">Development</a>
  </p>
</div>

<!-- Screenshot of the dashboard goes here: ![Hangar dashboard](docs/images/dashboard.png) -->

## Why Hangar

A homelab tends to end up as a folder of `compose.yml` files, a `.env` full of secrets, and a
handful of shell aliases to bring things up in the right order. Hangar keeps that model — plain
Compose files in a git repository you own — and adds what is tedious to do by hand:

- **A store you own.** Every app is a folder with a `compose.yml` in your own git repository.
  Hangar clones it, links the apps you install, and runs `docker compose` against them.
- **Apps at a glance.** Status, containers, live logs and stats for every installed stack, with
  up (with pull and force-recreate as options), restart and down one click away and their output
  streamed as they run.
- **Terminals**, back with #182: a shell in any running container, beside its logs, and one on the host over SSH,
  from the header.
- **Image updates.** Every four hours Hangar asks the registries whether a newer image exists
  for what you run, and every night it can pull and recreate the outdated apps for you.
- **One global environment.** Hangar scans the installed stacks for the `${VARIABLES}` they
  reference and lists the ones still to fill in `.env.global`, which you edit from the UI.
- **A dashboard.** Widgets for Docker, Backrest, Beszel, Frigate, Gluetun, Jellyfin, Miniflux,
  tcg-collector and GitHub releases, laid out from the store's `hangar.yml`.
- **Backups.** Each app's data folder can be archived into a zip, on a cron schedule or by hand,
  with include and exclude globs, the app stopped meanwhile if need be. The archives are
  downloaded from the app's page.
- **Notifications.** Available updates, the result of the nightly auto-update and failed backups
  land in the notification menu.
- **Docker Swarm.** When the host is in a swarm, the Cluster page shows its nodes and stacks,
  creates or joins a swarm, and deploys the installed apps that ship a `compose.swarm.yml`.
- **Edit in place.** The `compose.yml` of each app and the store's `hangar.yml` can be edited
  from the browser, validated before they are written.

## Quick start

Hangar runs as a single container that talks to the host's Docker daemon.

```yaml
# compose.yml
services:
  hangar:
    image: ghcr.io/4thlabs/hangar:latest
    container_name: hangar
    environment:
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
    stop_grace_period: 2m
```

List who signs in in your store's `config/hangar.yml`:

```yaml
users:
  - name: Ana
    email: ana@example.com
```

Print the hash of each user's password:

```bash
docker run --rm -it --entrypoint hangar ghcr.io/4thlabs/hangar:latest user hash
```

Create a `.env` next to `compose.yml`, each hash single-quoted, as `<NAME>_PASSWORD_HASH`, the user's name in upper
case:

```dotenv
DOMAIN=example.com
HANGAR_STORE_URL=https://github.com/you/your-hangar-store.git
HANGAR_URL=http://192.168.1.10:3010   # the address you open Hangar at, exactly: https://hangar.example.com behind a proxy
HANGAR_SECRET=CHANGE-ME               # what `openssl rand -base64 32` prints
ANA_PASSWORD_HASH='$argon2id$v=19$m=19456,t=2,p=1$…'
```

Pass each hash to the container with a line of its own under `environment:`,
`- <NAME>_PASSWORD_HASH=${<NAME>_PASSWORD_HASH}`, as
[Getting started](docs/getting-started.md#a-users-password-hash) explains. To keep a hash out of the `.env` and out of
`docker inspect`, put it in a Docker secret instead, named by `<NAME>_PASSWORD_HASH_FILE`
([Getting started](docs/getting-started.md#from-a-docker-secret)). `HANGAR_SECRET` and Hangar's other secrets take a
`_FILE` too, as `HANGAR_SECRET_FILE` ([Getting started](docs/getting-started.md#secrets-in-files)).

Then start it, and clone the store:

```bash
docker compose up -d
docker exec hangar hangar store install
```

Open the address you put in `HANGAR_URL`, and sign in: Hangar refuses a sign-in from any other origin, so
`HANGAR_URL` must be that exact origin, `http://<host>:3010` without a proxy. The full walkthrough, including the layout of the data directory and the
reverse proxy, is in [Getting started](docs/getting-started.md). Coming from 1.x? Read
[Upgrading from 1.x](docs/upgrading.md) first.

## Documentation

| Guide                                      | What it covers                                                        |
| ------------------------------------------ | --------------------------------------------------------------------- |
| [Getting started](docs/getting-started.md) | Running the container, environment variables, first launch, updates   |
| [Upgrading from 1.x](docs/upgrading.md)    | What 2.0 keeps, what starts empty, the users, the variables           |
| [The store](docs/store.md)                 | Repository layout, `compose.yml` conventions, `hangar.yml` reference  |
| [Widgets](docs/widgets.md)                 | Every dashboard widget, its options and the API key it reads          |
| [Docker Swarm](docs/swarm.md)              | The Cluster page, nodes, `compose.swarm.yml` and deploying to a swarm |
| [CLI](docs/cli.md)                         | Driving the store from a terminal                                     |
| [Development](docs/development.md)         | Running from source, scripts, tests and architecture                  |

## Built with

[Rust](https://www.rust-lang.org) on [Tokio](https://tokio.rs), with [quoll](https://github.com/4thlabs/quoll) for the
server, its contract and its clients, and [axum](https://github.com/tokio-rs/axum) beneath it. The page is
[React](https://react.dev) on [Vite](https://vite.dev), with [TanStack Router](https://tanstack.com/router),
[TanStack Query](https://tanstack.com/query) on the hooks [orval](https://orval.dev) writes from the contract,
[TanStack Form](https://tanstack.com/form), [Paraglide](https://inlang.com/m/gerre34r/library-inlang-paraglideJs),
[Tailwind CSS](https://tailwindcss.com) and [shadcn/ui](https://ui.shadcn.com).
App icons come from [selfh.st/icons](https://selfh.st/icons), widget icons from
[Dashboard Icons](https://dashboardicons.com), and the clock's from [Fluent Emoji](https://github.com/microsoft/fluentui-emoji).
