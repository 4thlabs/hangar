//! Hangar's server, on `hangar-core` and quoll: the routes of `hangar-api`'s contract, under `/api`, the MCP endpoint
//! at `/mcp`, which gives an agent most of them as tools, and the page, the Vite build of `web/`, on one origin. Its
//! [`Settings`] come from the environment, checked once at the start. Every route of the contract but those of signing
//! in and the health route takes a session, the signed cookie of a user of `hangar.yml`, or a user's token as
//! `Authorization: Bearer`. `/mcp` answers `initialize` and `tools/list` to anyone, as the tools are the contract's,
//! which is no secret; a `tools/call` goes to its route with the MCP request's credentials, and a call with none is
//! the route's 401.
//! The store's routes run on the core's `Store`: its apps, each with the URL the reverse proxy serves it at, which the
//! search palette lists too, its `hangar.yml`, `.env.global`, and its sync, which runs apart from the request that
//! starts it. The Docker routes read a cache of the daemon that its events keep fresh. The
//! notifications are one list for every user, kept in a JSON file of the data directory and pushed as they are filed,
//! and the compose commands of the Apps pages run in batches on their own, their output streamed and kept for a page
//! that comes back. The jobs run on their crons in the server's process, one at a time per queue: the image check, which
//! tells the Docker pages the apps that have an update, and the update of those apps, every night.
//! The dashboard's widgets read their services, one route each, through a quoll contract of each service's own: a
//! card asks the parts it shows, each a call of the service, kept by the call and made only when a page asks. Hangar
//! updates itself through a relay container that pulls its image and recreates its compose service.

mod app;
mod app_locks;
mod auth;
mod backups;
mod changes;
mod compose;
mod docker;
mod failure;
mod health;
mod jobs;
mod notifications;
mod self_update;
mod services;
mod settings;
mod store;
mod store_files;
mod swarm;
mod timestamp;
mod trailing_slash;
mod widgets;

pub use app::{App, router, server};
pub use settings::{AuthSettings, OidcSettings, Secret, SettingError, Settings, SettingsError};
