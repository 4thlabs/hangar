# syntax=docker/dockerfile:1

# The Rust binaries: `hangar-server`, the server, and `hangar`, the CLI, for `docker exec -it hangar hangar store up`.
# Alpine's Rust targets musl, which links them statically: the CLI is the same binary as the release's, built for the
# platform of the image. cargo-chef builds the dependencies in a layer of their own, which the registry cache keeps
# until Cargo.lock or a manifest changes.
FROM rust:1-alpine AS chef

# Package versions are coupled to the Alpine base repository.
# hadolint ignore=DL3018
RUN apk add --no-cache musl-dev
RUN cargo install cargo-chef --locked --version 0.1.78

WORKDIR /src

FROM chef AS planner

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo chef prepare --recipe-path recipe.json

# The contract's OpenAPI document, which `openapi` prints and the page's TypeScript is written from: `hangar-api` alone,
# with its default features, as `cargo quoll gen` builds it to write web/openapi.json. A stage of its own, so that the
# page builds while the server does.
FROM chef AS contract

COPY --from=planner /src/recipe.json ./
RUN cargo chef cook --locked -p hangar-api --recipe-path recipe.json

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo build --locked -p hangar-api --bin openapi \
    && target/debug/openapi > openapi.json

# The server and the CLI.
FROM chef AS server

COPY --from=planner /src/recipe.json ./
RUN cargo chef cook --release --locked -p hangar-server -p hangar-cli --recipe-path recipe.json

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates

# The tag of a release, which the binaries print for `--version` and the health route: CI passes it on a `v*` tag alone.
ARG HANGAR_VERSION=""
RUN cargo build --release --locked -p hangar-server -p hangar-cli \
    && cp target/release/hangar target/release/hangar-server /usr/local/bin/

# The page: orval's TypeScript from the document, then Vite's build, as `cargo quoll build` runs them.
FROM node:24-alpine AS page

WORKDIR /web

COPY web/package.json web/package-lock.json ./
RUN npm ci

COPY web ./
COPY --from=contract /src/openapi.json ./
# `--no`: the orval of package-lock.json, which `npm ci` installed, never one npx downloads.
RUN npx --no orval && npm run build

FROM alpine:3

# The Docker CLI and compose for the stacks, git for the store, the time zones the jobs' crons are read in, `TZ` or
# /etc/localtime, which the server reads from /usr/share/zoneinfo, and tini, PID 1: the server waits for the commands it
# runs, never for what they leave. A `docker` it stops leaves its `docker compose` plugin, a `git` its helpers, to the
# init, which must reap them or they stay zombies.
# Package versions are coupled to the Alpine base repository.
# hadolint ignore=DL3018
RUN apk add --no-cache docker-cli docker-cli-compose git tini tzdata

WORKDIR /app

# HANGAR_STORE_URL, DOMAIN, HANGAR_URL and HANGAR_SECRET have no default on purpose: the store carries the stacks and
# their categories, so it is the operator's own repository, and the rest are the operator's own too. Supply them at run
# time or the server refuses to start. It listens on 0.0.0.0:3010 unless HOST and PORT say otherwise. HOME is in the
# data volume, so that git's global config, which the entrypoint writes, outlives the container. NO_COLOR keeps the
# colours' escape codes out of `docker logs`.
ENV PUID=1000 \
    PGID=1000 \
    HOME=/app/data \
    HANGAR_DATA_DIR=/app/data \
    HANGAR_PAGE_DIR=/app/web \
    NO_COLOR=1

COPY --from=server /usr/local/bin/hangar /usr/local/bin/hangar-server /usr/local/bin/
COPY --from=page /web/dist ./web
COPY --chmod=755 docker-entrypoint.sh /

VOLUME ["/app/data"]

EXPOSE 3010

# On the port the server listens on, over the loopback: a HOST that sets it must cover 127.0.0.1, as 0.0.0.0 does.
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD wget --quiet --spider "http://127.0.0.1:${PORT:-3010}/api/health" || exit 1

# Runs as root; PUID:PGID are passed through to the stacks, which inherit the server's environment.
ENTRYPOINT ["/sbin/tini", "--", "/docker-entrypoint.sh"]
