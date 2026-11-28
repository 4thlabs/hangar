import type { SwarmStack } from "#libs/api";
import {
  parseStackHealths,
  parseStackNodes,
  parseStackOrigins,
  parseStacksSort,
  stackHealths,
  type ClusterSearch,
  type StackOrigin,
  type StackSortColumn,
} from "#modules/cluster/helpers/cluster-search.ts";
import { searchByName } from "#modules/common/helpers/search-by-name.ts";
import { sortRows } from "#modules/common/helpers/table-sort.ts";

/** How many stacks each option of each filter keeps, over every stack. */
export type StackCounts = {
  health: ReadonlyMap<string, number>;
  node: ReadonlyMap<string, number>;
  origin: ReadonlyMap<string, number>;
};

/** What each sortable column compares on: the health by severity, the best first. */
const sortValues: Record<StackSortColumn, (stack: SwarmStack) => number | string> = {
  name: stack => stack.name,
  health: stack => stackHealths.indexOf(stack.health),
  replicas: stack => stack.desired,
  nodes: stack => stack.placement.length,
};

/** Whether the swarm runs a stack of it: an installed app that can run in the swarm and runs in none is listed too. */
export function isDeployed(stack: SwarmStack): boolean {
  return stack.health !== "undeployed";
}

/** Who deployed `stack`, as far as Hangar can tell: one it can deploy again is Hangar's. */
export function stackOrigin(stack: SwarmStack): StackOrigin {
  return stack.manageable ? "hangar" : "other";
}

/**
 * The stacks the search keeps: those of the healths, the nodes and the origins ticked, an empty selection being no
 * filter, then those whose name matches `q`, by relevance, then in the order of the column it sorts by.
 */
export function filterStacks(stacks: readonly SwarmStack[], search: ClusterSearch): SwarmStack[] {
  const healths = parseStackHealths(search.health);
  const nodes = parseStackNodes(search.node);
  const origins = parseStackOrigins(search.origin);
  const sort = parseStacksSort(search.sort);

  const kept = stacks.filter(
    stack =>
      (healths.length === 0 || healths.includes(stack.health)) &&
      (nodes.length === 0 || stack.placement.some(place => nodes.includes(place.hostname))) &&
      (origins.length === 0 || origins.includes(stackOrigin(stack))),
  );

  const found = searchByName(search.q ?? "", kept);

  // A column asked for wins over relevance.
  return sort ? sortRows(found, sort, sortValues[sort.column]) : found;
}

/** How many of `stacks` each option of each filter keeps: a node counts the stacks with a task on it. */
export function stackCounts(stacks: readonly SwarmStack[]): StackCounts {
  return {
    health: countOf(stacks.map(stack => stack.health)),
    node: countOf(stacks.flatMap(stack => stack.placement.map(place => place.hostname))),
    origin: countOf(stacks.map(stackOrigin)),
  };
}

/** How many times each of `values` comes. */
function countOf(values: readonly string[]): ReadonlyMap<string, number> {
  const counts = new Map<string, number>();

  for (const value of values) {
    counts.set(value, (counts.get(value) ?? 0) + 1);
  }

  return counts;
}
