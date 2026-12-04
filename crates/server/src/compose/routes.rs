//! The routes of the group `Compose`: a batch started and its output, the batches kept, and the output of one again.

use hangar_api::{ComposeBatch, ComposeEvent, ComposeRequest, ComposeServer, Shown, Versioned};
use quoll::{Events, Response, Result};

use crate::App;
use crate::auth::SignedIn;
use crate::changes::{batches_version, shown_version};

impl ComposeServer for App {
    async fn run(
        &self,
        _: &SignedIn,
        request: ComposeRequest,
    ) -> Result<Response<Events<ComposeEvent>>> {
        let kept = self.compose.start(request.action, &request.apps).await?;

        Ok(Response::new(kept.events()))
    }

    async fn batches(&self, _: &SignedIn) -> Result<Response<Versioned<Vec<ComposeBatch>>>> {
        let batches = self.compose.views();
        let versions = vec![shown_version(Shown::Batches, batches_version(&batches))];

        Ok(Response::new(Versioned {
            value: batches,
            versions,
        }))
    }

    async fn output(&self, _: &SignedIn, id: u64) -> Result<Response<Events<ComposeEvent>>> {
        Ok(Response::new(self.compose.batch(id)?.events()))
    }
}
