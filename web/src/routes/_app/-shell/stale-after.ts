import type { QueryKey } from "@tanstack/react-query";
import {
  getComposeBatchesQueryKey,
  getDockerOverviewQueryKey,
  getDockerProjectsQueryKey,
  getSwarmViewQueryKey,
} from "#libs/api";
import type { Shown } from "#modules/common/api/follow-queries.ts";
import { serviceCardQueries } from "#modules/widgets/api/service-card-queries.ts";

/**
 * The reads a change of `shown` makes stale, each a key or the start of several: what the page reads again when the
 * follow stream tells it. The containers say which apps are installed too, which the swarm lists as the apps it may
 * deploy; an image check says which apps have an update. Nothing for a value a newer server tells, which this page
 * does not show. The keys are orval's, which the modules' options keep, and not their options: the frame loads this
 * before any page, and would load every read of theirs with it.
 */
export function staleAfter(shown: Shown): readonly QueryKey[] {
  switch (shown.kind) {
    case "containers":
      return [getDockerProjectsQueryKey(), getSwarmViewQueryKey()];
    case "images":
      return [getDockerProjectsQueryKey()];
    case "overview":
      return [getDockerOverviewQueryKey()];
    case "batches":
      return [getComposeBatchesQueryKey()];
    case "swarm":
      return [getSwarmViewQueryKey()];
    case "card":
      return [serviceCardQueries(shown.service, shown.widget)];
  }

  return [];
}
