import type { NodeAction, SwarmCluster, SwarmNode } from "#libs/api";
import { clusterLabels } from "#modules/cluster/helpers/cluster-labels.ts";
import { m } from "#paraglide/messages.js";

/** What the confirmation of a node action says, before anything is sent: its sentences, each a message of its own. */
export type NodeConfirmation = { title: string; sentences: string[]; destructive: boolean };

/** How each action moves the number of managers, which the fault tolerance follows. */
const managerDelta: Readonly<Record<NodeAction, number>> = {
  promote: 1,
  demote: -1,
  drain: 0,
  activate: 0,
  remove: 0,
};

/** How many managers can fail before the others no longer form a majority, as the server counts it. */
export function faultTolerance(managers: number): number {
  return Math.max(0, Math.floor((managers - 1) / 2));
}

/**
 * The confirmation of `action` on `node`: what it does, then how many manager failures the cluster tolerates after it.
 * Demoting the node Hangar runs on also costs Hangar its view of the cluster.
 */
export function nodeConfirmation(cluster: SwarmCluster, node: SwarmNode, action: NodeAction): NodeConfirmation {
  const tolerance = faultTolerance(cluster.managers + managerDelta[action]);

  const sentences = [
    clusterLabels.consequence[action]({ hostname: node.hostname, count: node.tasks }),
    m.cluster_confirm_tolerance({ count: tolerance }),
  ];

  if (action === "demote" && node.id === cluster.currentNodeId) {
    sentences.push(m.cluster_confirm_loses_view());
  }

  return {
    title: m.cluster_confirm_title({ action: clusterLabels.action[action](), hostname: node.hostname }),
    sentences,
    destructive: action === "remove" || action === "demote",
  };
}
