import type { QueryFilters } from "@tanstack/react-query";
import {
  getComposeBatchesQueryKey,
  getDockerOverviewQueryKey,
  getDockerProjectsQueryKey,
  getSwarmViewQueryKey,
} from "#libs/api";
import type { Shown } from "#modules/common/api/follow-queries.ts";
import { serviceCardQueries } from "#modules/widgets/api/service-card-queries.ts";

/**
 * The reads a change of `shown` makes stale, each by its key or the start of several: what the page compares, and reads
 * again, when the follow stream tells it. An image check says which apps have an update. The swarm view is its key
 * alone, as it lists the swarm's version only: the tasks of a stack under it hold none, and are polled. Nothing for a
 * value a newer server tells, which this page does not show. The keys are orval's, which the modules' options keep, and
 * not their options: the frame loads this before any page, and would load every read of theirs with it.
 */
export function staleAfter(shown: Shown): readonly QueryFilters[] {
  switch (shown.kind) {
    case "containers":
    case "images":
      return [{ queryKey: getDockerProjectsQueryKey() }];
    case "overview":
      return [{ queryKey: getDockerOverviewQueryKey() }];
    case "batches":
      return [{ queryKey: getComposeBatchesQueryKey() }];
    case "swarm":
      return [{ queryKey: getSwarmViewQueryKey(), exact: true }];
    case "card":
      return [{ queryKey: serviceCardQueries(shown.service, shown.widget) }];
  }

  return [];
}
