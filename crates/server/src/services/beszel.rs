//! Beszel: the systems a hub monitors, from its PocketBase.

use futures::future::OptionFuture;
use hangar_api::{BeszelData, BeszelRead, BeszelSystem, Float};
use serde::Deserialize;

use super::card::Card;
use super::error::LoadError;
use super::{Declared, Service};

quoll::api! {
    /// The PocketBase of a Beszel hub, under `/api`. Its key, a Beszel API token, goes in `Authorization` as it is:
    /// PocketBase reads a raw token there.
    #[server(none)]
    pub(super) api BeszelApi = "/api";

    pub(super) group Records {
        GET "/collections/systems/records?sort={sort}&fields={fields}&perPage={per_page}"
            => systems(sort: &str, fields: &str, per_page: u32) -> Page<System>;
    }
}

/// A page of a collection: PocketBase pages every list.
#[derive(Debug, Deserialize)]
pub(super) struct Page<T> {
    items: Vec<T>,
}

/// A system, with the fields the card reads.
#[derive(Debug, Deserialize)]
pub(super) struct System {
    id: String,
    name: String,
    status: String,
    /// Empty, or missing, for a system that never reported.
    #[serde(default)]
    info: Info,
}

/// What the agent of a system last reported, under Beszel's one-letter keys.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Info {
    /// The uptime, in seconds.
    u: Option<f64>,
    /// The CPU used, out of 100.
    cpu: Option<f64>,
    /// The memory used, out of 100.
    mp: Option<f64>,
    /// The root disk used, out of 100.
    dp: Option<f64>,
    /// The hottest sensor, in °C.
    dt: Option<f64>,
    /// The CPU's model.
    m: Option<String>,
}

/// The fields of a system the card reads, the only ones asked for.
const FIELDS: &str = "id,name,status,info";

/// More systems than a hub monitors, on one page.
const PER_PAGE: u32 = 100;

/// The status of a system whose readings are current.
const UP: &str = "up";

/// Beszel, as the widgets read it.
pub(super) struct Beszel;

impl Card for Beszel {
    type Read = BeszelRead;
    type Data = BeszelData;
    type Client = BeszelApiClient;
    type Options<'a> = ();

    const NAME: &'static str = "Beszel";

    fn shown(widget: String, read: Self::Read) -> hangar_api::ShownCard {
        hangar_api::ShownCard::Beszel { widget, read }
    }

    fn options<'a>(found: Declared<'a>) -> Option<()> {
        match found {
            Declared::Beszel(_) => Some(()),
            _ => None,
        }
    }

    /// The client of the Beszel hub of `service`, which sends its token as the whole of `Authorization`, written by
    /// hand: quoll leaves that header to its `Bearer` and `Basic`.
    ///
    /// # Errors
    ///
    /// When the token cannot go in a header, as one with a line break.
    fn client(service: &Service) -> Result<BeszelApiClient, LoadError> {
        let Some(token) = service.key() else {
            return service.keyless_client::<BeszelApi>("Beszel");
        };

        service.client::<BeszelApi>("Beszel", Some(Service::authorization(token, "Beszel")?))
    }

    /// The parts `read` asks of the Beszel hub, read with `client`.
    async fn load<'a>(
        client: &BeszelApiClient,
        (): Self::Options<'a>,
        read: BeszelRead,
    ) -> Result<BeszelData, LoadError> {
        let BeszelRead { systems } = read;
        let systems = OptionFuture::from(systems.then(|| Self::systems(client))).await;

        Ok(BeszelData {
            systems: systems.transpose()?,
        })
    }
}

impl Beszel {
    /// The systems, by name, as the hub's own page lists them.
    async fn systems(client: &BeszelApiClient) -> Result<Vec<BeszelSystem>, LoadError> {
        let page = client
            .records()
            .systems("name", FIELDS, PER_PAGE)
            .await
            .map_err(LoadError::call("list Beszel's systems"))?;

        Ok(page
            .items
            .into_iter()
            .map(|system| BeszelSystem {
                up: system.status == UP,
                id: system.id,
                name: system.name,
                status: system.status,
                // Whole seconds: an agent reports them so, and a float the page would round anyway.
                uptime: system.info.u.map(|seconds| seconds.max(0.0) as u64),
                cpu: Float(system.info.cpu.unwrap_or_default()),
                memory: Float(system.info.mp.unwrap_or_default()),
                disk: Float(system.info.dp.unwrap_or_default()),
                temperature: system.info.dt.map(Float),
                cpu_model: system.info.m,
            })
            .collect())
    }
}
