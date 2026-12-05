//! gluetun: where its tunnel exits, from its control server.

use futures::future::OptionFuture;
use hangar_api::{GluetunData, GluetunPublicIp, GluetunRead};
use quoll::client;
use serde::{Deserialize, Deserializer};

use super::card::Card;
use super::error::LoadError;
use super::{Declared, Service};

quoll::api! {
    /// The control server of gluetun, which versions its API under `/v1`.
    #[server(none)]
    pub(super) api GluetunApi = "/v1";

    /// A key of the control server.
    pub(super) scheme ApiKey = header "X-API-Key";

    #[auth(ApiKey)]
    pub(super) group Control {
        /// `null` before gluetun has looked its address up.
        GET "/publicip/ip" => public_ip() -> Option<PublicIp>;
    }
}

/// The address the tunnel exits from, each field as text: gluetun leaves out those it has no value for.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct PublicIp {
    #[serde(deserialize_with = "PublicIp::text")]
    public_ip: String,
    #[serde(deserialize_with = "PublicIp::text")]
    city: String,
    #[serde(deserialize_with = "PublicIp::text")]
    country: String,
}

impl PublicIp {
    /// A field as text: anything but a string reads as empty, as the Waku version reads it.
    fn text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
        match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::String(text) => Ok(text),
            _ => Ok(String::new()),
        }
    }
}

/// gluetun, as the widgets read it.
pub(super) struct Gluetun;

impl Card for Gluetun {
    type Read = GluetunRead;
    type Data = GluetunData;
    type Client = GluetunApiClient;
    type Options<'a> = ();

    const NAME: &'static str = "gluetun";

    fn shown(widget: String, read: Self::Read) -> hangar_api::ShownCard {
        hangar_api::ShownCard::Gluetun { widget, read }
    }

    fn options<'a>(found: Declared<'a>) -> Option<()> {
        match found {
            Declared::Gluetun(_) => Some(()),
            _ => None,
        }
    }

    /// The client of the gluetun of `service`, with its key.
    fn client(service: &Service) -> Result<GluetunApiClient, LoadError> {
        service.client::<GluetunApi>("gluetun", service.key().map(client::key::<ApiKey>))
    }

    /// The parts `read` asks of gluetun.
    async fn load<'a>(
        client: &GluetunApiClient,
        (): Self::Options<'a>,
        read: GluetunRead,
    ) -> Result<GluetunData, LoadError> {
        let GluetunRead { public_ip } = read;
        let public_ip = OptionFuture::from(public_ip.then(|| Self::public_ip(client))).await;

        Ok(GluetunData {
            public_ip: public_ip.transpose()?,
        })
    }
}

impl Gluetun {
    /// Where the tunnel exits. A failed call says that the control server did not answer, not that the tunnel is down:
    /// an empty address says that.
    async fn public_ip(client: &GluetunApiClient) -> Result<GluetunPublicIp, LoadError> {
        let public_ip = client
            .control()
            .public_ip()
            .await
            .map_err(LoadError::call("read gluetun's public address"))?
            .unwrap_or_default();

        Ok(GluetunPublicIp {
            public_ip: public_ip.public_ip,
            city: public_ip.city,
            country: public_ip.country,
        })
    }
}
