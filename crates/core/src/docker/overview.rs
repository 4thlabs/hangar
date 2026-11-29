//! The usage of the whole host, as the daemon's info and its lists of images, containers and volumes report it.

use std::collections::HashSet;

use super::engine::{
    ContainerSummary, Containers as _, ImageSummary, Images as _, SystemInfo, Usage as _,
    VolumeList, Volumes as _,
};
use super::{Docker, DockerError};

/// The usage of the whole host: every container, image and volume the daemon has, not only those of Hangar's apps.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DockerOverview {
    /// The daemon's version, as `29.0.1`.
    pub version: String,
    /// The memory of the host, in bytes: what a container with no limit of its own may take.
    pub memory: u64,
    /// Its containers.
    pub containers: ContainerCounts,
    /// Its images.
    pub images: ImageCounts,
    /// Its volumes.
    pub volumes: VolumeCounts,
}

/// How many containers the daemon has, in all and by what they do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ContainerCounts {
    /// Every container, in any state.
    pub total: u64,
    /// The running ones.
    pub running: u64,
    /// The stopped ones; with the running ones, not every container: a paused one is neither.
    pub stopped: u64,
}

/// How many images the daemon has, and how many no container uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ImageCounts {
    /// Every image.
    pub total: u64,
    /// The images no container uses, running or not.
    pub unused: u64,
}

/// How many volumes of the local driver the daemon has, and how many are mounted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct VolumeCounts {
    /// Every volume of the local driver.
    pub total: u64,
    /// The volumes a container mounts, running or not.
    pub in_use: u64,
    /// The others.
    pub unused: u64,
}

/// What the overview is made of, each list asked of the daemon at once.
struct Lists {
    info: SystemInfo,
    images: Vec<ImageSummary>,
    /// Every container, in any state.
    containers: Vec<ContainerSummary>,
    /// The volumes of the local driver.
    volumes: VolumeList,
    /// The volumes of the local driver that no container mounts.
    dangling: VolumeList,
}

impl DockerOverview {
    /// The overview of what the daemon's info and lists say.
    fn new(lists: Lists) -> Self {
        let Lists {
            info,
            images,
            containers,
            volumes,
            dangling,
        } = lists;
        let count = |count: usize| count as u64;
        let used: HashSet<&str> = containers
            .iter()
            .map(|container| container.image_id.as_str())
            .collect();
        let unused_images = images
            .iter()
            .filter(|image| !used.contains(image.id.as_str()))
            .count();
        let volumes_total = count(volumes.volumes.len());
        // The two lists are read at once: a volume made or removed between them may count in one alone.
        let unused_volumes = count(dangling.volumes.len()).min(volumes_total);

        Self {
            version: info.server_version,
            memory: info.mem_total,
            containers: ContainerCounts {
                total: info.containers,
                running: info.containers_running,
                stopped: info.containers_stopped,
            },
            images: ImageCounts {
                total: count(images.len()),
                unused: count(unused_images),
            },
            volumes: VolumeCounts {
                total: volumes_total,
                in_use: volumes_total - unused_volumes,
                unused: unused_volumes,
            },
        }
    }
}

impl Docker {
    /// The volumes of the local driver, as the overview counts them.
    const LOCAL_VOLUMES: &str = r#"{"driver":["local"]}"#;
    /// The volumes of the local driver that no container mounts.
    const DANGLING_LOCAL_VOLUMES: &str = r#"{"driver":["local"],"dangling":["true"]}"#;

    /// The usage of the whole host, from the daemon's info and its lists of images, containers and volumes, all asked
    /// at once. None of them walks the volumes or sizes the containers, as the daemon's disk usage did: a caller that
    /// reads it often may still keep it.
    ///
    /// # Errors
    ///
    /// [`DockerError::Daemon`] when the daemon does not answer one of the calls.
    pub async fn overview(&self) -> Result<DockerOverview, DockerError> {
        let usage = self.engine.usage();
        let images = self.engine.images();
        let containers = self.engine.containers();
        let volumes = self.engine.volumes();
        let (info, image_list, container_list, volume_list, dangling) = tokio::join!(
            usage.info(),
            images.list(),
            containers.list(true, "{}"),
            volumes.list(Self::LOCAL_VOLUMES),
            volumes.list(Self::DANGLING_LOCAL_VOLUMES),
        );

        Ok(DockerOverview::new(Lists {
            info: info.map_err(|error| DockerError::daemon("read the daemon's info", error))?,
            images: image_list
                .map_err(|error| DockerError::daemon("list the daemon's images", error))?,
            containers: container_list
                .map_err(|error| DockerError::daemon("list the daemon's containers", error))?,
            volumes: volume_list
                .map_err(|error| DockerError::daemon("list the daemon's volumes", error))?,
            dangling: dangling
                .map_err(|error| DockerError::daemon("list the daemon's unused volumes", error))?,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_containers_the_images_and_the_volumes_of_the_host() {
        let lists = Lists {
            info: serde_json::from_value(serde_json::json!({
                "ServerVersion": "29.0.1",
                "Containers": 5,
                "ContainersRunning": 3,
                "ContainersPaused": 1,
                "ContainersStopped": 1,
                "MemTotal": 16_000,
            }))
            .expect("an info"),
            images: serde_json::from_value(serde_json::json!([
                { "Id": "sha256:running" },
                { "Id": "sha256:stopped" },
                { "Id": "sha256:unused" },
            ]))
            .expect("an image list"),
            // A stopped container still uses its image.
            containers: serde_json::from_value(serde_json::json!([
                { "Id": "a", "ImageID": "sha256:running", "State": "running" },
                { "Id": "b", "ImageID": "sha256:running", "State": "running" },
                { "Id": "c", "ImageID": "sha256:stopped", "State": "exited" },
            ]))
            .expect("a container list"),
            volumes: serde_json::from_value(serde_json::json!({
                "Volumes": [{ "Name": "data" }, { "Name": "cache" }, { "Name": "old" }, { "Name": "tmp" }],
            }))
            .expect("a volume list"),
            dangling: serde_json::from_value(serde_json::json!({
                "Volumes": [{ "Name": "old" }, { "Name": "tmp" }, { "Name": "cache" }],
            }))
            .expect("a volume list"),
        };

        assert_eq!(
            DockerOverview::new(lists),
            DockerOverview {
                version: "29.0.1".to_owned(),
                memory: 16_000,
                containers: ContainerCounts {
                    total: 5,
                    running: 3,
                    stopped: 1,
                },
                images: ImageCounts {
                    total: 3,
                    unused: 1,
                },
                volumes: VolumeCounts {
                    total: 4,
                    in_use: 1,
                    unused: 3,
                },
            }
        );
    }
}
