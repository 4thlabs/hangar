import { getWidgetsPlacementsQueryOptions } from "#libs/api";

/**
 * How long the dashboard's reads stay in the page once no card shows them: until the page is reloaded, the
 * maintainer's decision (#253). Back on the dashboard, its cards show what they last read at once, and read again in
 * the background as before; with Query's default of 5 minutes, a return after that showed every skeleton again. Their
 * `staleTime` stays as it is. Query keeps the longest `gcTime` its observers gave a read: a read the dashboard shares
 * with another page, as Docker's, stays too once the dashboard has shown it.
 */
export const keptUntilReload = Infinity;

/** The reads of the dashboard. */
export const widgetsQueries = {
  /** The widgets `hangar.yml` places, in their columns. */
  placements: () => getWidgetsPlacementsQueryOptions({ query: { gcTime: keptUntilReload } }),
};
