import type { StackHealth, SwarmCluster, SwarmStack, SwarmView } from "#libs/api";
import { parseStacksSort, type ClusterSearch, type StacksSort } from "#modules/cluster/helpers/cluster-search.ts";
import { filterStacks } from "#modules/cluster/helpers/cluster-stacks.ts";
import { m } from "#paraglide/messages.js";

/** What `/cluster` says of a node that cannot describe the cluster, with the command that moves it on, if any. */
export type EmptySwarm = {
  state: Exclude<SwarmView["state"], "manager">;
  title: string;
  description: string;
  command: string | null;
};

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

/** The dot before a stack's health: full, half or empty as its replicas run, dotted when it runs nowhere yet. */
export const healthSymbols: Readonly<Record<StackHealth, string>> = {
  running: "●",
  partial: "◐",
  stopped: "○",
  undeployed: "◌",
};

/** The color of that dot. */
export const healthClasses: Readonly<Record<StackHealth, string>> = {
  running: "text-emerald-600 dark:text-emerald-400",
  partial: "text-amber-600 dark:text-amber-400",
  stopped: "text-destructive",
  undeployed: "text-muted-foreground",
};

/** How many characters of the cluster's id the page shows, as the `docker` CLI shortens ids. */
const shortIdLength = 12;

/** The cluster's id, shortened as the `docker` CLI shortens it. */
export function shortClusterId(id: string): string {
  return id.slice(0, shortIdLength);
}

/** What `/cluster` says of a node that cannot describe the cluster: `null` on a manager, which shows it. */
export function emptySwarm(view: SwarmView): EmptySwarm | null {
  switch (view.state) {
    case "inactive":
      return {
        state: view.state,
        title: m.cluster_empty_inactive_title(),
        description: m.cluster_empty_inactive_description(),
        command: null,
      };
    case "pending":
      return {
        state: view.state,
        title: m.cluster_empty_pending_title(),
        description: m.cluster_empty_pending_description(),
        command: null,
      };
    case "locked":
      return {
        state: view.state,
        title: m.cluster_empty_locked_title(),
        description: m.cluster_empty_locked_description(),
        command: "docker swarm unlock",
      };
    case "error":
      return {
        state: view.state,
        title: m.cluster_empty_error_title(),
        // The daemon's own words of the node's state, as Docker reports it.
        description: view.reason || m.cluster_empty_error_description(),
        command: null,
      };
    case "worker":
      return {
        state: view.state,
        title: m.cluster_empty_worker_title(),
        description: m.cluster_empty_worker_description({
          managers: view.managers.join(", ") || m.cluster_empty_unknown_address(),
        }),
        command: "docker node ls",
      };
    case "manager":
      return null;
  }
}
