import type { SwarmCluster, SwarmStack, SwarmView } from "#libs/api";
import { emptySwarm, shortClusterId, type EmptySwarm } from "#modules/cluster/helpers/cluster-labels.ts";
import { parseStacksSort, type ClusterSearch, type StacksSort } from "#modules/cluster/helpers/cluster-search.ts";
import { filterStacks } from "#modules/cluster/helpers/cluster-stacks.ts";

/** What `/cluster` shows of the swarm: the cluster of a manager, with the stacks the search keeps, or why there is none. */
export type ClusterView = {
  /** The cluster, on a manager; `null` on a node that cannot describe it. */
  cluster: SwarmCluster | null;
  /** What the page says of a node that cannot describe the cluster; `null` on a manager. */
  empty: EmptySwarm | null;
  /** Whether the node is in no swarm, and can create or join one. */
  canSetUp: boolean;
  /** The cluster's id, shortened. */
  shortId: string;
  /** The stacks the search keeps, in its order. */
  visible: SwarmStack[];
  sort: StacksSort;
  /** The stack whose sheet is open, as the swarm lists it now; `null` once it lists it no longer, or for none. */
  open: SwarmStack | null;
};

/** What `/cluster` shows of `view`, the stacks narrowed and ordered by `search`, and the stack `openStack` names. */
export function clusterView(view: SwarmView, search: ClusterSearch, openStack: string | null): ClusterView {
  const cluster = view.state === "manager" ? view : null;

  return {
    cluster,
    empty: emptySwarm(view),
    canSetUp: view.state === "inactive",
    shortId: cluster ? shortClusterId(cluster.id) : "",
    visible: cluster ? filterStacks(cluster.stacks, search) : [],
    sort: parseStacksSort(search.sort),
    open: cluster?.stacks.find(stack => stack.name === openStack) ?? null,
  };
}
