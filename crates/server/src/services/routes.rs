//! The routes of the group `Services`: each service's card, read for a placement, and the images they name.

use hangar_api::{
    BackrestData, BackrestRead, BeszelData, BeszelRead, FinnhubData, FinnhubRead, ForgejoData,
    ForgejoRead, FrigateData, FrigateRead, GithubData, GithubRead, GluetunData, GluetunRead,
    JellyfinData, JellyfinRead, MinifluxData, MinifluxRead, ServicesServer, TcgCollectorData,
    TcgCollectorRead,
};
use http::header::CACHE_CONTROL;
use quoll::{Bytes, Response, Result};

use super::{Declared, Image};
use crate::App;
use crate::auth::SignedIn;

impl ServicesServer for App {
    async fn backrest(
        &self,
        _: &SignedIn,
        widget: String,
        read: BackrestRead,
    ) -> Result<Response<BackrestData>> {
        let services = &self.services;
        let is = |found: &Declared<'_>| matches!(found, Declared::Backrest(_));
        let card = services.card(&widget, is, &services.backrest, read).await?;

        Ok(Response::new(card))
    }

    async fn beszel(
        &self,
        _: &SignedIn,
        widget: String,
        read: BeszelRead,
    ) -> Result<Response<BeszelData>> {
        let services = &self.services;
        let is = |found: &Declared<'_>| matches!(found, Declared::Beszel(_));
        let card = services.card(&widget, is, &services.beszel, read).await?;

        Ok(Response::new(card))
    }

    async fn finnhub(
        &self,
        _: &SignedIn,
        widget: String,
        read: FinnhubRead,
    ) -> Result<Response<FinnhubData>> {
        let services = &self.services;
        let is = |found: &Declared<'_>| matches!(found, Declared::Finnhub { .. });
        let card = services.card(&widget, is, &services.finnhub, read).await?;

        Ok(Response::new(card))
    }

    async fn forgejo(
        &self,
        _: &SignedIn,
        widget: String,
        read: ForgejoRead,
    ) -> Result<Response<ForgejoData>> {
        let services = &self.services;
        let is = |found: &Declared<'_>| matches!(found, Declared::Forgejo { .. });
        let card = services.card(&widget, is, &services.forgejo, read).await?;

        Ok(Response::new(card))
    }

    async fn frigate(
        &self,
        _: &SignedIn,
        widget: String,
        read: FrigateRead,
    ) -> Result<Response<FrigateData>> {
        let services = &self.services;
        let is = |found: &Declared<'_>| matches!(found, Declared::Frigate(_));
        let card = services.card(&widget, is, &services.frigate, read).await?;

        Ok(Response::new(card))
    }

    async fn github(
        &self,
        _: &SignedIn,
        widget: String,
        read: GithubRead,
    ) -> Result<Response<GithubData>> {
        let services = &self.services;
        let is = |found: &Declared<'_>| matches!(found, Declared::Github { .. });
        let card = services.card(&widget, is, &services.github, read).await?;

        Ok(Response::new(card))
    }

    async fn gluetun(
        &self,
        _: &SignedIn,
        widget: String,
        read: GluetunRead,
    ) -> Result<Response<GluetunData>> {
        let services = &self.services;
        let is = |found: &Declared<'_>| matches!(found, Declared::Gluetun(_));
        let card = services.card(&widget, is, &services.gluetun, read).await?;

        Ok(Response::new(card))
    }

    async fn jellyfin(
        &self,
        _: &SignedIn,
        widget: String,
        read: JellyfinRead,
    ) -> Result<Response<JellyfinData>> {
        let services = &self.services;
        let is = |found: &Declared<'_>| matches!(found, Declared::Jellyfin { .. });
        let card = services.card(&widget, is, &services.jellyfin, read).await?;

        Ok(Response::new(card))
    }

    async fn miniflux(
        &self,
        _: &SignedIn,
        widget: String,
        read: MinifluxRead,
    ) -> Result<Response<MinifluxData>> {
        let services = &self.services;
        let is = |found: &Declared<'_>| matches!(found, Declared::Miniflux(_));
        let card = services.card(&widget, is, &services.miniflux, read).await?;

        Ok(Response::new(card))
    }

    async fn tcg_collector(
        &self,
        _: &SignedIn,
        widget: String,
        read: TcgCollectorRead,
    ) -> Result<Response<TcgCollectorData>> {
        let services = &self.services;
        let is = |found: &Declared<'_>| matches!(found, Declared::TcgCollector { .. });
        let card = services
            .card(&widget, is, &services.tcg_collector, read)
            .await?;

        Ok(Response::new(card))
    }

    async fn image(&self, _: &SignedIn, widget: String, id: String) -> Result<Response<Bytes>> {
        let image = self.services.image(&widget, &id).await?;

        Ok(Response::new(image).header(CACHE_CONTROL, Image::CACHE))
    }
}
