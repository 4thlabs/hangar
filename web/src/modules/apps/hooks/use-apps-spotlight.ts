import { useQuery } from "@tanstack/react-query";
import { spotlightQueries } from "#modules/apps/api/spotlight-queries.ts";
import { appsSpotlightSource } from "#modules/apps/helpers/apps-spotlight-source.ts";
import { appsSpotlightItems } from "#modules/apps/helpers/apps-spotlight.ts";
import type { SpotlightSourceResults } from "#modules/common/helpers/spotlight-items.ts";

/**
 * The installed apps, as the search palette's source: read while `read`, the palette open on them, and again at each
 * opening. The apps of the last read stay listed when a later one fails, which is told beside them, but not while they
 * are read again: the query keeps its error until a read succeeds.
 */
export function useAppsSpotlight(read: boolean): SpotlightSourceResults {
  const { data, isError, fetchStatus } = useQuery(spotlightQueries.apps(read));

  if (data) {
    return {
      source: appsSpotlightSource,
      results: { status: "ready", items: appsSpotlightItems(data), readFailed: isError && fetchStatus !== "fetching" },
    };
  }

  return { source: appsSpotlightSource, results: { status: isError ? "failed" : "pending" } };
}
