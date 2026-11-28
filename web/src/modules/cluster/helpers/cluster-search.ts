import { StackHealth } from "#libs/api";
import { parseSort, serializeSort, type SortState } from "#modules/common/helpers/table-sort.ts";

/** The sortable columns of the stacks' table. */
export type StackSortColumn = "name" | "health" | "replicas" | "nodes";

/** The order of the stacks' table: a column and its direction, or `null` for the default order. */
export type StacksSort = SortState<StackSortColumn>;

/** Whether Hangar can deploy a stack again, an installed app with a `compose.swarm.yml`, or something else deployed it. */
export type StackOrigin = "hangar" | "other";

/**
 * The search of `/cluster`, as the Waku version writes it: `q`, the name the navbar's search field narrows the stacks
 * by, `health`, `node` and `origin`, the filters ticked, comma-separated, and `sort`, a column, `-` before it for
 * descending.
 */
export type ClusterSearch = {
  q?: string | undefined;
  health?: string | undefined;
  node?: string | undefined;
  origin?: string | undefined;
  sort?: string | undefined;
};

/** Every health, from the best, in the order the filter lists them and the column sorts them. */
export const stackHealths: readonly StackHealth[] = [
  StackHealth.running,
  StackHealth.partial,
  StackHealth.stopped,
  StackHealth.undeployed,
];

/** Both origins, in the order the filter lists them. */
export const stackOrigins: readonly StackOrigin[] = ["hangar", "other"];

/** The sortable columns, in the table's order. */
export const stackSortColumns: readonly StackSortColumn[] = ["name", "health", "replicas", "nodes"];

/** The search of a URL: a value of another type left out, an unknown health, origin or column dropped. */
export function validateClusterSearch(search: Record<string, unknown>): ClusterSearch {
  const text = (value: unknown) => (typeof value === "string" && value !== "" ? value : undefined);
  const sort = parseStacksSort(search.sort);

  const validated: ClusterSearch = {
    q: text(search.q),
    health: joinedValues(parseStackHealths(search.health)),
    node: joinedValues(parseStackNodes(search.node)),
    origin: joinedValues(parseStackOrigins(search.origin)),
    sort: sort ? serializeSort(sort) : undefined,
  };

  return Object.fromEntries(Object.entries(validated).filter(([, value]) => value !== undefined));
}

/** The healths `health` ticks, in the menu's order. */
export function parseStackHealths(health: unknown): StackHealth[] {
  const ticked = new Set(listed(health));

  return stackHealths.filter(candidate => ticked.has(candidate));
}

/** The hostnames `node` ticks, as written: one no node has keeps no stack. */
export function parseStackNodes(node: unknown): string[] {
  return listed(node);
}

/** The origins `origin` ticks, in the menu's order. */
export function parseStackOrigins(origin: unknown): StackOrigin[] {
  const ticked = new Set(listed(origin));

  return stackOrigins.filter(candidate => ticked.has(candidate));
}

/** The order `sort` names, `null` for the default one. */
export function parseStacksSort(sort: unknown): StacksSort {
  return typeof sort === "string" ? parseSort(sort, stackSortColumns) : null;
}

/** The comma-separated `values`, `undefined` for none. */
export function joinedValues(values: readonly string[]): string | undefined {
  return values.length > 0 ? values.join(",") : undefined;
}

/** The values of a comma-separated param, none for another type. */
function listed(value: unknown): string[] {
  return typeof value === "string" ? value.split(",").filter(Boolean) : [];
}
