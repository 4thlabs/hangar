import type {
  JoinRole,
  NodeAction,
  NodeAvailability,
  NodeRole,
  NodeStatus,
  StackHealth,
  SwarmNode,
  SwarmView,
} from "#libs/api";
import type { StackOrigin } from "#modules/cluster/helpers/cluster-search.ts";
import { m } from "#paraglide/messages.js";

/** A badge's look, as `Badge` takes it. */
type BadgeVariant = "default" | "secondary" | "outline" | "destructive";

/** What `/cluster` says of a node that cannot describe the cluster, with the command that moves it on, if any. */
export type EmptySwarm = {
  state: Exclude<SwarmView["state"], "manager">;
  title: string;
  description: string;
  command: string | null;
};

/** The words of each value `cluster` shows a label of, by the type that lists them: a new value is a type error here. */
export const clusterLabels = {
  role: {
    leader: m.cluster_role_leader,
    manager: m.cluster_role_manager,
    worker: m.cluster_role_worker,
  } satisfies Record<NodeRole, () => string>,
  status: {
    ready: m.cluster_status_ready,
    down: m.cluster_status_down,
    unknown: m.cluster_status_unknown,
    disconnected: m.cluster_status_disconnected,
  } satisfies Record<NodeStatus, () => string>,
  availability: {
    active: m.cluster_availability_active,
    pause: m.cluster_availability_pause,
    drain: m.cluster_availability_drain,
  } satisfies Record<NodeAvailability, () => string>,
  health: {
    running: m.cluster_health_running,
    partial: m.cluster_health_partial,
    stopped: m.cluster_health_stopped,
    undeployed: m.cluster_health_undeployed,
  } satisfies Record<StackHealth, () => string>,
  origin: {
    hangar: m.cluster_origin_hangar,
    other: m.cluster_origin_other,
  } satisfies Record<StackOrigin, () => string>,
  /** What each node action's button says. */
  action: {
    promote: m.cluster_actions_promote,
    demote: m.cluster_actions_demote,
    drain: m.cluster_actions_drain,
    activate: m.cluster_actions_activate,
    remove: m.cluster_actions_remove,
  } satisfies Record<NodeAction, () => string>,
  /** What each node action did, for its toast. */
  done: {
    promote: m.cluster_done_promote,
    demote: m.cluster_done_demote,
    drain: m.cluster_done_drain,
    activate: m.cluster_done_activate,
    remove: m.cluster_done_remove,
  } satisfies Record<NodeAction, (params: { hostname: string }) => string>,
  /** What each node action does, in the sentence its confirmation starts with. */
  consequence: {
    promote: m.cluster_confirm_promote,
    demote: m.cluster_confirm_demote,
    drain: m.cluster_confirm_drain,
    activate: m.cluster_confirm_activate,
    remove: m.cluster_confirm_remove,
  } satisfies Record<NodeAction, (params: { hostname: string; count: number }) => string>,
  /** The title of each role's join command. */
  joinRole: {
    worker: m.cluster_tokens_add_worker,
    manager: m.cluster_tokens_add_manager,
  } satisfies Record<JoinRole, () => string>,
  /** What a rotation of each role's token did, for its toast. */
  rotated: {
    worker: m.cluster_tokens_rotated_worker,
    manager: m.cluster_tokens_rotated_manager,
  } satisfies Record<JoinRole, () => string>,
};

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

/** A manager in its spec only, which the quorum does not count. */
export function isOutsideRaft(node: Pick<SwarmNode, "role" | "isRaftMember">): boolean {
  return node.role === "manager" && !node.isRaftMember;
}

/** The node's role in a word, a manager outside Raft told apart from one the quorum counts. */
export function roleLabel(node: Pick<SwarmNode, "role" | "isRaftMember">): string {
  return isOutsideRaft(node) ? m.cluster_role_outside_raft() : clusterLabels.role[node.role]();
}

/** The leader alone is filled: a plain manager would otherwise read as one at a glance. */
export function roleVariant(node: Pick<SwarmNode, "role" | "isRaftMember">): BadgeVariant {
  if (node.role === "leader") {
    return "default";
  }

  return node.role === "manager" && node.isRaftMember ? "secondary" : "outline";
}

/** A node the managers cannot reach reads as a fault; one they hear from, as a plain fact. */
export function statusVariant(status: NodeStatus): BadgeVariant {
  return status === "ready" ? "secondary" : "destructive";
}

/** A drained or paused node takes no new task, which stands out. */
export function availabilityVariant(availability: NodeAvailability): BadgeVariant {
  return availability === "active" ? "secondary" : "outline";
}

/** A label as `docker node update --label-add` writes it: `key=value`, or the key alone when it has no value. */
export function labelText(key: string, value: string): string {
  return value ? `${key}=${value}` : key;
}

/** A node's labels, by key. */
export function sortedLabels(labels: Readonly<Record<string, string>>): [string, string][] {
  return Object.entries(labels).sort(([left], [right]) => left.localeCompare(right));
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
