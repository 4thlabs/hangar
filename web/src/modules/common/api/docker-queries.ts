import type { QueryKey } from "@tanstack/react-query";
import {
  ApiError,
  getDockerOverviewQueryOptions,
  getDockerProjectQueryOptions,
  getDockerProjectsQueryOptions,
} from "#libs/api";

/**
 * How often a Docker read is made again while the tab is visible, in milliseconds (#265): the server keeps what it
 * serves warm, so a change made outside Hangar shows within this. TanStack stops while the tab is hidden. Hangar's own
 * commands read again at once.
 */
export const dockerPollMs = 10_000;

/**
 * The poll of a Docker read that may answer a 404, as an app no longer installed or a stack removed, by its last
 * `error`: none once it did, as it would answer the same. A command of Hangar's or the Retry reads it again, and the
 * poll comes back with its data.
 */
export function dockerPollUnlessGone(error: unknown): number | false {
  return error instanceof ApiError && error.status === 404 ? false : dockerPollMs;
}

/** The reads of the Docker routes, which the apps' pages and the dashboard's Docker card share, each polled. */
export const dockerQueries = {
  /** Every installed app, by name. */
  projects: () => getDockerProjectsQueryOptions({ query: { refetchInterval: dockerPollMs } }),
  /** One installed app, its services and containers; a 404 for one that is not installed. */
  project: (project: string) =>
    getDockerProjectQueryOptions(project, {
      query: { refetchInterval: query => dockerPollUnlessGone(query.state.error) },
    }),
  /** The daemon's version, its containers, images and volumes, and the host's memory. */
  overview: () => getDockerOverviewQueryOptions({ query: { refetchInterval: dockerPollMs } }),
};

/** Every read of the Docker routes, the compose batches and the swarm included: the start of their keys. */
export const allDockerQueries: QueryKey = ["api", "docker"];
