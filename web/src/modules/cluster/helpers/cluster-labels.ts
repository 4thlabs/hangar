import type { JoinRole, NodeAction, NodeAvailability, NodeRole, NodeStatus, StackHealth } from "#libs/api";
import type { StackOrigin } from "#modules/cluster/helpers/cluster-search.ts";
import { m } from "#paraglide/messages.js";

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
