//! The contract of the Docker Engine API: the routes Hangar calls, and the fields of their answers it reads.

mod swarm;

use std::collections::HashMap;
use std::fmt;

use quoll::{ByteStream, JsonLines};
use serde::{Deserialize, Deserializer, Serialize};

pub(crate) use swarm::{
    NodeInfo, NodeSpec, ServiceInfo, ServiceLogs, SwarmInfo, SwarmInit, SwarmInspection, SwarmJoin,
    TaskInfo,
};

quoll::api! {
    /// The Docker Engine API, version 1.44, which Docker 25 and later serve: Docker 29 serves no older one.
    #[server(none)]
    #[error(EngineMessage)]
    pub(crate) api Engine = "/v1.44";

    pub(crate) group Containers {
        /// `filters` is the JSON of a map from a filter to its values, as `{"label":["com.docker.compose.project"]}`.
        GET "/containers/json?all={all}&filters={filters}"
            => list(all: bool, filters: &str) -> Vec<ContainerSummary>;
        GET "/containers/{id}/json" => inspect(id: &str) -> ContainerInspection;
        POST "/containers/create?name={name}" => create(name: &str, request: &ContainerCreate) -> ContainerCreated;
        /// Answers 304 for a container that runs already.
        POST "/containers/{id}/start" => start(id: &str);
        /// Without `force`: the daemon refuses a container that runs. With `volumes`, its anonymous volumes go with it,
        /// as the one the image's `VOLUME` gives the relay of Hangar's update of itself.
        DELETE "/containers/{id}?v={volumes}" => remove(id: &str, volumes: bool);
        /// Multiplexed frames, `application/vnd.docker.multiplexed-stream`, or the bytes as they are for a container
        /// with a TTY, `application/vnd.docker.raw-stream`.
        GET "/containers/{id}/logs?follow={follow}&stdout={stdout}&stderr={stderr}&timestamps={timestamps}&tail={tail}"
            => logs(id: &str, follow: bool, stdout: bool, stderr: bool, timestamps: bool, tail: &str) -> ByteStream;
        /// With `stream` false and `one-shot` true, one sample at once, with no `precpu_stats`.
        GET "/containers/{id}/stats?stream={stream}&one-shot={one_shot}"
            => stats(id: &str, stream: bool, one_shot: bool) -> StatsSample;
    }

    pub(crate) group System {
        /// Sent as `application/jsonl` by Docker 29 and later, as `application/json` before. `filters` is written
        /// as for the containers.
        GET "/events?filters={filters}" => events(filters: &str) -> JsonLines<Event>;
    }

    /// The usage of the whole host, apart from the events, which a test fakes alone.
    pub(crate) group Usage {
        GET "/info" => info() -> SystemInfo;
        /// The daemon's slowest call: it sizes every image, container and volume.
        GET "/system/df" => disk_usage() -> DiskUsage;
    }

    /// The swarm this daemon belongs to: the cluster-wide calls answer 503 on a node that is not a manager.
    pub(crate) group Swarm {
        GET "/swarm" => inspect() -> SwarmInspection;
        /// Answers the new node's id, which nothing reads.
        POST "/swarm/init" => init(request: &SwarmInit);
        POST "/swarm/join" => join(request: &SwarmJoin);
        /// The whole spec goes back, at the version it was read at.
        POST "/swarm/update?version={version}&rotateWorkerToken={rotate_worker}&rotateManagerToken={rotate_manager}"
            => update(version: u64, rotate_worker: bool, rotate_manager: bool, spec: &serde_json::Value);
    }

    pub(crate) group Nodes {
        GET "/nodes" => list() -> Vec<NodeInfo>;
        /// The whole spec goes back, at the version it was read at.
        POST "/nodes/{id}/update?version={version}" => update(id: &str, version: u64, spec: &NodeSpec);
        /// Without `force`: the daemon refuses a node that is still ready, or a manager.
        DELETE "/nodes/{id}" => remove(id: &str);
    }

    pub(crate) group Services {
        /// With `status`, each service carries its counts of running and desired tasks.
        GET "/services?status={status}" => list(status: bool) -> Vec<ServiceInfo>;
        /// As a container's logs, framed unless the service has a TTY, as the content type says.
        GET "/services/{id}/logs" => logs(id: &str, query options: &ServiceLogs) -> ByteStream;
    }

    pub(crate) group Tasks {
        /// `filters` is written as for the containers.
        GET "/tasks?filters={filters}" => list(filters: &str) -> Vec<TaskInfo>;
    }

    pub(crate) group Images {
        GET "/images/json" => list() -> Vec<ImageSummary>;
        /// What the registry serves for `reference`, asked by the daemon with its credentials: a call to the registry,
        /// which counts against its rate limit.
        GET "/distribution/{reference}/json" => distribution(reference: &str) -> DistributionInspection;
    }
}

/// A field that Docker may send as `null` where it means empty, as the `Attributes` of an event or the `Labels` of
/// a container: read as its default, rather than failing the whole value.
pub(crate) fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// The body of Docker's errors, `{"message": "..."}`, which are not RFC 9457 problems.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct EngineMessage {
    pub(crate) message: String,
}

/// Docker's message, which the error of a call says after its status: `another api answered 404: No such container`.
impl fmt::Display for EngineMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// A container as `GET /containers/json` lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct ContainerSummary {
    pub(crate) id: String,
    /// Each with a leading `/`, as Docker writes them.
    #[serde(deserialize_with = "null_as_default")]
    pub(crate) names: Vec<String>,
    pub(crate) image: String,
    /// The id of the image it was created from, `sha256:...`, which a pull of its reference does not change.
    #[serde(rename = "ImageID")]
    pub(crate) image_id: String,
    /// `running`, `exited`...
    pub(crate) state: String,
    /// What `docker ps` shows, with the healthcheck at its end: `Up 5 minutes (unhealthy)`.
    pub(crate) status: String,
    #[serde(deserialize_with = "null_as_default")]
    pub(crate) labels: HashMap<String, String>,
    #[serde(deserialize_with = "null_as_default")]
    pub(crate) ports: Vec<Port>,
}

/// A port of a container, published on the host or only exposed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct Port {
    #[serde(rename = "IP")]
    pub(crate) ip: Option<String>,
    pub(crate) private_port: u16,
    /// Missing for a port the container exposes without publishing it.
    pub(crate) public_port: Option<u16>,
    /// `tcp`, `udp` or `sctp`.
    #[serde(rename = "Type")]
    pub(crate) protocol: String,
}

/// What `GET /containers/{id}/json` adds to the list: the image as it was written, the healthcheck and the restarts;
/// and what Hangar's update of itself reads of its own container: its image's id, its labels and its mounts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct ContainerInspection {
    /// The id of the image it was created from, `sha256:...`.
    pub(crate) image: String,
    pub(crate) restart_count: Option<u64>,
    pub(crate) state: InspectedState,
    #[serde(deserialize_with = "null_as_default")]
    pub(crate) config: InspectedConfig,
    #[serde(deserialize_with = "null_as_default")]
    pub(crate) mounts: Vec<Mount>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct InspectedConfig {
    /// The image as the container was created with it, `nginx:alpine`, which the list rewrites as the image's id,
    /// `sha256:...`, once the reference names another image.
    pub(crate) image: String,
    #[serde(deserialize_with = "null_as_default")]
    pub(crate) labels: HashMap<String, String>,
    /// Its environment, `NAME=value`: the image's, with what it was started with over it.
    #[serde(deserialize_with = "null_as_default")]
    pub(crate) env: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct InspectedState {
    pub(crate) running: bool,
    /// Missing for a container that declares no healthcheck.
    pub(crate) health: Option<InspectedHealth>,
}

/// A mount of a container: a bind mount's `Source` is a path on the host.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct Mount {
    pub(crate) source: String,
    pub(crate) destination: String,
}

/// The body of `POST /containers/create`: what the relay of Hangar's update of itself runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct ContainerCreate {
    pub(crate) image: String,
    pub(crate) entrypoint: Vec<String>,
    /// Empty, so that the image's own command is not passed to the entrypoint.
    pub(crate) cmd: Vec<String>,
    /// `NAME=value`.
    pub(crate) env: Vec<String>,
    pub(crate) working_dir: String,
    pub(crate) healthcheck: CreateHealthcheck,
    pub(crate) host_config: CreateHostConfig,
}

/// The healthcheck of a container created, in place of its image's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct CreateHealthcheck {
    /// `["NONE"]` turns off the image's.
    pub(crate) test: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct CreateHostConfig {
    /// `source:destination`, a host path to a path in the container.
    pub(crate) binds: Vec<String>,
}

/// What `POST /containers/create` answers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub(crate) struct ContainerCreated {
    #[serde(rename = "Id")]
    pub(crate) id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct InspectedHealth {
    /// `starting`, `healthy`, `unhealthy` or `none`.
    pub(crate) status: String,
}

/// A sample of `GET /containers/{id}/stats`: the fields the metrics are computed from. Each may be missing, as on a
/// container that stopped meanwhile, or on Windows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub(crate) struct StatsSample {
    pub(crate) cpu_stats: CpuStats,
    pub(crate) memory_stats: MemoryStats,
    pub(crate) networks: Option<HashMap<String, NetworkStats>>,
    pub(crate) blkio_stats: BlkioStats,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub(crate) struct CpuStats {
    pub(crate) cpu_usage: CpuUsage,
    pub(crate) system_cpu_usage: Option<u64>,
    pub(crate) online_cpus: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub(crate) struct CpuUsage {
    pub(crate) total_usage: Option<u64>,
    /// Only with cgroup v1.
    pub(crate) percpu_usage: Option<Vec<u64>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub(crate) struct MemoryStats {
    pub(crate) usage: Option<u64>,
    pub(crate) limit: Option<u64>,
    /// The cgroup's own counters, `inactive_file` among them.
    #[serde(deserialize_with = "null_as_default")]
    pub(crate) stats: HashMap<String, u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub(crate) struct NetworkStats {
    pub(crate) rx_bytes: u64,
    pub(crate) tx_bytes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub(crate) struct BlkioStats {
    /// Null with some versions of cgroup v2.
    pub(crate) io_service_bytes_recursive: Option<Vec<BlkioEntry>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub(crate) struct BlkioEntry {
    /// `read` or `write`, spelled `Read` and `Write` by some versions.
    pub(crate) op: String,
    pub(crate) value: u64,
}

/// What `GET /info` says of the daemon and its containers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct SystemInfo {
    pub(crate) server_version: String,
    pub(crate) containers: u64,
    pub(crate) containers_running: u64,
    pub(crate) containers_stopped: u64,
    /// The memory of the host, in bytes.
    pub(crate) mem_total: u64,
    /// What the storage driver says of itself, in pairs: `["driver-type", "io.containerd.snapshotter.v1"]` with
    /// containerd's image store.
    #[serde(deserialize_with = "null_as_default")]
    pub(crate) driver_status: Vec<Vec<String>>,
    /// This node's place in a swarm.
    #[serde(deserialize_with = "null_as_default")]
    pub(crate) swarm: SwarmInfo,
}

/// What `GET /system/df` says of the disk the images and volumes take.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct DiskUsage {
    /// The size of every layer, each once however many images share it.
    pub(crate) layers_size: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub(crate) images: Vec<ImageUsage>,
    #[serde(deserialize_with = "null_as_default")]
    pub(crate) volumes: Vec<VolumeUsage>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct ImageUsage {
    /// How many containers use it; `-1` when the daemon did not count them.
    pub(crate) containers: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct VolumeUsage {
    pub(crate) usage_data: Option<VolumeUsageData>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct VolumeUsageData {
    /// How many containers mount it; `-1` when the daemon did not count them.
    pub(crate) ref_count: i64,
}

/// An image as `GET /images/json` lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct ImageSummary {
    /// `sha256:...`, as a container's `ImageID`.
    pub(crate) id: String,
    /// `name@sha256:...`, one per registry it was pulled from or pushed to; none for an image built here.
    #[serde(deserialize_with = "null_as_default")]
    pub(crate) repo_digests: Vec<String>,
}

/// What `GET /distribution/{reference}/json` says the registry serves for a reference.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct DistributionInspection {
    pub(crate) descriptor: Descriptor,
}

/// The manifest, or the index of manifests, a registry serves for a reference.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub(crate) struct Descriptor {
    /// `sha256:...`, as the `RepoDigests` of an image pulled from it end with.
    pub(crate) digest: String,
}

/// An event of `GET /events`: the kind of what it happened to, and that thing's attributes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub(crate) struct Event {
    /// `container`, `image`, `volume`...
    #[serde(rename = "Type")]
    pub(crate) kind: String,
    #[serde(rename = "Actor", deserialize_with = "null_as_default")]
    pub(crate) actor: Actor,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct Actor {
    /// The labels of a container, its `name` and its `image`, among others.
    #[serde(deserialize_with = "null_as_default")]
    pub(crate) attributes: HashMap<String, String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_an_event_whose_attributes_are_null_as_one_with_none() {
        let event: Event = serde_json::from_str(
            r#"{"Type":"volume","Action":"prune","Actor":{"ID":"","Attributes":null}}"#,
        )
        .expect("an event");

        assert_eq!(event.kind, "volume");
        assert!(event.actor.attributes.is_empty());
    }

    #[test]
    fn reads_a_container_whose_labels_and_ports_are_null_as_one_with_none() {
        let summary: ContainerSummary =
            serde_json::from_str(r#"{"Id":"abc","Names":null,"Labels":null,"Ports":null}"#)
                .expect("a list entry");

        assert_eq!(summary.id, "abc");
        assert!(summary.labels.is_empty() && summary.ports.is_empty() && summary.names.is_empty());
    }

    #[test]
    fn reads_a_disk_usage_whose_images_and_volumes_are_null_as_none() {
        let usage: DiskUsage =
            serde_json::from_str(r#"{"LayersSize":42,"Images":null,"Volumes":null}"#)
                .expect("a disk usage");

        assert_eq!(usage.layers_size, 42);
        assert!(usage.images.is_empty() && usage.volumes.is_empty());
    }

    #[test]
    fn reads_an_image_with_no_digest_as_one_with_none() {
        let image: ImageSummary = serde_json::from_str(r#"{"Id":"sha256:abc","RepoDigests":null}"#)
            .expect("a list entry");

        assert_eq!(image.id, "sha256:abc");
        assert!(image.repo_digests.is_empty());
    }
}
