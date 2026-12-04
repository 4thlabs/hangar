import type { QueryKey } from "@tanstack/react-query";
import { getDockerOverviewQueryOptions, getDockerProjectQueryOptions, getDockerProjectsQueryOptions } from "#libs/api";
import { readValue } from "#modules/common/helpers/read-value.ts";

/**
 * How often a Docker read is made again while the tab is visible, in milliseconds (#265): the server keeps what it
 * serves warm, so a change made outside Hangar shows within this. TanStack stops while the tab is hidden. Hangar's own
 * commands read again at once.
 */
export const dockerPollMs = 10_000;

/**
 * The reads of the Docker routes, which the apps' pages and the dashboard's Docker card share, each polled, each giving
 * its value alone: the versions it was built from stay in the cache's data.
 */
export const dockerQueries = {
  /** Every installed app, by name. */
  projects: () => getDockerProjectsQueryOptions({ query: { refetchInterval: dockerPollMs, select: readValue } }),
  /** One installed app, its services and containers; a 404 for one that is not installed. */
  project: (project: string) =>
    getDockerProjectQueryOptions(project, { query: { refetchInterval: dockerPollMs, select: readValue } }),
  /** The daemon's version, its containers, images and volumes, and the host's memory. */
  overview: () => getDockerOverviewQueryOptions({ query: { refetchInterval: dockerPollMs, select: readValue } }),
};

/** Every read of the Docker routes, the compose batches and the swarm included: the start of their keys. */
export const allDockerQueries: QueryKey = ["api", "docker"];
