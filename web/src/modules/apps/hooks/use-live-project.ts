import { useQuery } from "@tanstack/react-query";
import { isUnknownProject } from "#modules/apps/helpers/project-errors.ts";
import { useDockerStats } from "#modules/apps/hooks/use-docker-stats.ts";
import { dockerQueries } from "#modules/common/api/docker-queries.ts";
import { useDockerChanges } from "#modules/common/hooks/use-docker-changes.ts";

/** An installed app as Docker runs it now, from {@link useLiveProject}. */
export type LiveProject = ReturnType<typeof useLiveProject>;

/**
 * The app `project` as Docker runs it: its read, again when the server says the containers changed, and the live usage
 * of its containers. One call feeds every piece of a page that shows them, so that the page opens one stream of each.
 *
 * `detail` is the read the page may show: none once a read failed, as TanStack keeps the last data after a read again
 * fails, which would read as what runs now. `isNotInstalled` tells the failure of an app that is not installed,
 * `docker.unknown_project`, which runs nothing. The stats follow the containers of `detail` alone.
 */
export function useLiveProject(project: string) {
  const query = useQuery(dockerQueries.project(project));
  const detail = query.error ? undefined : query.data;
  const isNotInstalled = isUnknownProject(query.error);
  const { stats } = useDockerStats(detail?.summary.containerIds ?? []);

  // Makes the read stale when the server says the containers changed.
  useDockerChanges();

  return { project, query, detail, isNotInstalled, stats };
}
