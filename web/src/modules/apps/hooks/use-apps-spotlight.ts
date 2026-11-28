import { useQuery } from "@tanstack/react-query";
import { spotlightQueries } from "#modules/apps/api/spotlight-queries.ts";
import { appsSpotlightSource } from "#modules/apps/helpers/apps-spotlight-source.ts";
import { appsSpotlightItems } from "#modules/apps/helpers/apps-spotlight.ts";
import type { SpotlightSourceResults } from "#modules/common/helpers/spotlight-items.ts";

/**
 * The installed apps, as the search palette's source: read while it is `open`, and again at each opening. The apps of the
 * last read stay listed when a later one fails.
 */
export function useAppsSpotlight(open: boolean): SpotlightSourceResults {
  const { data, isError } = useQuery(spotlightQueries.apps(open));

  if (data) {
    return { source: appsSpotlightSource, results: { status: "ready", items: appsSpotlightItems(data) } };
  }

  return { source: appsSpotlightSource, results: { status: isError ? "failed" : "pending" } };
}
