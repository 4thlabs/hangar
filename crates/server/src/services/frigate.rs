//! Frigate: how its detection runs, and its latest events, and the thumbnail of each event, relayed.

use hangar_api::{
    Float, FrigateData, FrigateDetector, FrigateEvent, FrigateRead, FrigateStats, Limit,
};
use quoll::{Bytes, client};
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;

use super::card::Card;
use super::error::{Found, LoadError};
use super::fan_out::part;
use super::{Declared, Image, Moment, Service};

quoll::api! {
    /// Frigate's API, under `/api`.
    #[server(none)]
    pub(super) api FrigateApi = "/api";

    /// A key, when Frigate asks for one.
    pub(super) scheme ApiKey = header "X-API-Key";

    #[auth(ApiKey)]
    pub(super) group Nvr {
        GET "/events?limit={limit}" => events(limit: u32) -> Vec<Event>;
        GET "/stats" => stats() -> Stats;
        GET "/events/{id}/thumbnail.jpg" => thumbnail(id: &str) -> Bytes;
    }
}

/// An event, with the fields the card reads.
#[derive(Debug, Deserialize)]
pub(super) struct Event {
    id: String,
    camera: String,
    label: String,
    #[serde(default, deserialize_with = "Event::sub_label")]
    sub_label: Option<String>,
    /// In seconds since the epoch.
    start_time: f64,
}

impl Event {
    /// The sub label, which Frigate writes as text, or as its text and its score, `["Ana", 0.92]`.
    fn sub_label<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
        let label = match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::String(label) => Some(label),
            serde_json::Value::Array(parts) => match parts.into_iter().next() {
                Some(serde_json::Value::String(label)) => Some(label),
                _ => None,
            },
            _ => None,
        };

        Ok(label.filter(|label| !label.is_empty()))
    }
}

/// The stats, with the fields the card reads.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Stats {
    detection_fps: f64,
    cameras: HashMap<String, serde_json::Value>,
    detectors: InOrder<Detector>,
}

/// The entries of a JSON object in the order Frigate writes them, its config's: a map would sort them by name.
#[derive(Debug)]
struct InOrder<T>(Vec<(String, T)>);

impl<T> Default for InOrder<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for InOrder<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Entries<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for Entries<T> {
            type Value = InOrder<T>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries = Vec::new();

                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }

                Ok(InOrder(entries))
            }
        }

        deserializer.deserialize_map(Entries(PhantomData))
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Detector {
    /// In milliseconds.
    inference_speed: f64,
}

/// Frigate, as the widgets read it.
pub(super) struct Frigate;

impl Card for Frigate {
    type Read = FrigateRead;
    type Data = FrigateData;
    type Client = FrigateApiClient;
    type Options<'a> = ();

    const NAME: &'static str = "Frigate";

    fn shown(widget: String, read: Self::Read) -> hangar_api::ShownCard {
        hangar_api::ShownCard::Frigate { widget, read }
    }

    fn options<'a>(found: Declared<'a>) -> Option<()> {
        match found {
            Declared::Frigate(_) => Some(()),
            _ => None,
        }
    }

    /// The client of the Frigate of `service`, with its key.
    fn client(service: &Service) -> Result<FrigateApiClient, LoadError> {
        service.client::<FrigateApi>("Frigate", service.key().map(client::key::<ApiKey>))
    }

    /// The parts `read` asks of the Frigate.
    async fn load<'a>(
        client: &FrigateApiClient,
        (): Self::Options<'a>,
        read: FrigateRead,
    ) -> Result<FrigateData, LoadError> {
        let FrigateRead { stats, events } = read;
        let (stats, events) = tokio::try_join!(
            part(stats.then(|| Self::stats(client))),
            part(events.map(|limit| Self::events(client, limit))),
        )?;

        Ok(FrigateData { stats, events })
    }
}

impl Frigate {
    /// The thumbnail of the event `id`, `None` when Frigate has no such event, with `client`, the one its cards keep:
    /// an image is not kept, the browser keeps it a day.
    pub(super) async fn thumbnail(
        client: &FrigateApiClient,
        id: &str,
    ) -> Result<Option<Bytes>, LoadError> {
        client
            .nvr()
            .thumbnail(id)
            .await
            .found()
            .map_err(LoadError::call("fetch a thumbnail of Frigate's"))
    }

    /// How the detection runs: its cameras, its detectors in the order of Frigate's config.
    async fn stats(client: &FrigateApiClient) -> Result<FrigateStats, LoadError> {
        let stats = client
            .nvr()
            .stats()
            .await
            .map_err(LoadError::call("read Frigate's stats"))?;

        Ok(FrigateStats {
            camera_count: stats.cameras.len() as u64,
            detection_fps: Float(stats.detection_fps),
            detectors: stats
                .detectors
                .0
                .into_iter()
                .map(|(name, detector)| FrigateDetector {
                    name,
                    inference_speed: Float(detector.inference_speed),
                })
                .collect(),
        })
    }

    /// The `limit` latest events, newest first, each with its thumbnail named for the relay.
    async fn events(
        client: &FrigateApiClient,
        limit: Limit<50>,
    ) -> Result<Vec<FrigateEvent>, LoadError> {
        let events = client
            .nvr()
            .events(limit.get())
            .await
            .map_err(LoadError::call("list Frigate's events"))?;

        Ok(events
            .into_iter()
            .map(|event| FrigateEvent {
                thumbnail_id: Image::FrigateThumbnail(event.id.clone()).to_string(),
                id: event.id,
                camera: event.camera,
                label: event.label,
                sub_label: event.sub_label,
                start_time: Moment::from_seconds(event.start_time),
            })
            .collect())
    }
}
