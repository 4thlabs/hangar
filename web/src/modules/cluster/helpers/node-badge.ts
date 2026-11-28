import type { NodeAvailability, NodeStatus, SwarmNode } from "#libs/api";
import { clusterLabels } from "#modules/cluster/helpers/cluster-labels.ts";
import { m } from "#paraglide/messages.js";

// How `/cluster` shows a node: its badges, their words and looks, and its labels.

/** A badge's look, as `Badge` takes it. */
type BadgeVariant = "default" | "secondary" | "outline" | "destructive";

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
