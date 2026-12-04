//! The contract of Hangar's server, written with quoll: the routes of [`Api`], under `/api`, in one group per area,
//! and the types they carry. The server implements it, a Rust client calls it, and the page calls it through the
//! TypeScript that orval writes from its OpenAPI document, which the binary `openapi` prints.

mod api;
mod auth;
mod backups;
mod changes;
mod compose;
mod config;
mod docker;
mod editor;
mod env;
mod error;
mod float;
mod health;
mod jobs;
mod notifications;
mod self_update;
mod services;
mod store;
mod swarm;
mod widgets;

pub use api::*;
pub use auth::*;
pub use backups::*;
pub use changes::*;
pub use compose::*;
pub use config::*;
pub use docker::*;
pub use editor::*;
pub use env::*;
pub use error::*;
pub use float::*;
pub use health::*;
pub use jobs::*;
pub use notifications::*;
pub use self_update::*;
pub use services::*;
pub use store::*;
pub use swarm::*;
pub use widgets::*;
