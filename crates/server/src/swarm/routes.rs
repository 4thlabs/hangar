//! The routes of the group `Swarm`.

use hangar_api::{
    JoinCommands, JoinRole, LogEvent, LogRead, NodeChange, NodeLabelChanges, StackDeployEvent,
    StackTask, SwarmInit, SwarmJoin, SwarmServer, SwarmView, Versioned,
};
use http::header::CACHE_CONTROL;
use quoll::{Events, Response, Result};

use crate::App;
use crate::auth::SignedIn;

impl SwarmServer for App {
    async fn view(&self, _: &SignedIn) -> Result<Response<Versioned<SwarmView>>> {
        Ok(Response::new(self.swarm.view().await?))
    }

    async fn init(&self, _: &SignedIn, request: SwarmInit) -> Result<Response<()>> {
        Ok(Response::new(self.swarm.init(request).await?))
    }

    async fn join(&self, _: &SignedIn, request: SwarmJoin) -> Result<Response<()>> {
        Ok(Response::new(self.swarm.join(request).await?))
    }

    /// Never kept, by a browser's cache or a proxy's: they carry the tokens.
    async fn join_commands(&self, _: &SignedIn) -> Result<Response<JoinCommands>> {
        Ok(Response::new(self.swarm.join_commands().await?).header(CACHE_CONTROL, "no-store"))
    }

    async fn rotate_token(&self, _: &SignedIn, role: JoinRole) -> Result<Response<()>> {
        Ok(Response::new(self.swarm.rotate_token(role).await?))
    }

    async fn change_node(
        &self,
        _: &SignedIn,
        node: String,
        change: NodeChange,
    ) -> Result<Response<()>> {
        Ok(Response::new(
            self.swarm.change_node(&node, change.action).await?,
        ))
    }

    async fn change_labels(
        &self,
        _: &SignedIn,
        node: String,
        changes: NodeLabelChanges,
    ) -> Result<Response<()>> {
        Ok(Response::new(
            self.swarm.change_labels(&node, changes).await?,
        ))
    }

    async fn tasks(&self, _: &SignedIn, stack: String) -> Result<Response<Vec<StackTask>>> {
        Ok(Response::new(self.swarm.tasks(&stack).await?))
    }

    async fn service_logs(
        &self,
        _: &SignedIn,
        stack: String,
        service: String,
        read: LogRead,
    ) -> Result<Response<Events<LogEvent>>> {
        Ok(Response::new(
            self.swarm.service_logs(&stack, &service, read).await?,
        ))
    }

    async fn deploy(
        &self,
        _: &SignedIn,
        stack: String,
    ) -> Result<Response<Events<StackDeployEvent>>> {
        Ok(Response::new(self.swarm.deploy(&stack).await?))
    }

    async fn remove(&self, _: &SignedIn, stack: String) -> Result<Response<()>> {
        Ok(Response::new(self.swarm.remove(&stack).await?))
    }
}
