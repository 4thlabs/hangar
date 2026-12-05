import type { QueryKey } from "@tanstack/react-query";
import { getDockerOverviewQueryOptions, getDockerProjectQueryOptions, getDockerProjectsQueryOptions } from "#libs/api";
import { valueRead } from "#modules/common/api/value-read.ts";

/**
 * The reads of the Docker routes, which the apps' pages and the dashboard's Docker card share. None is polled: the
 * page's follow stream says when the server's value changed (#267), and Hangar's own commands read again at once.
 */
export const dockerQueries = {
  /** Every installed app, by name. */
  projects: () => valueRead(getDockerProjectsQueryOptions()),
  /** One installed app, its services and containers; a 404 for one that is not installed. */
  project: (project: string) => valueRead(getDockerProjectQueryOptions(project)),
  /** The daemon's version, its containers, images and volumes, and the host's memory. */
  overview: () => valueRead(getDockerOverviewQueryOptions()),
};

/** Every read of the Docker routes, the compose batches and the swarm included: the start of their keys. */
export const allDockerQueries: QueryKey = ["api", "docker"];
