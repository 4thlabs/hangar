import fuzzysort from "fuzzysort";
import type {
  SpotlightItem,
  SpotlightResults,
  SpotlightSource,
  SpotlightSourceResults,
} from "#modules/common/helpers/spotlight-items.ts";

// What the search palette shows of a search: apart from its shortcuts, as it is loaded with the palette, at its first
// opening, and fuzzysort with it.

/** One source's matches, as the palette groups them. */
export type SpotlightGroup = { source: SpotlightSource; items: SpotlightItem[] };

/** `items` by relevance to `query`, on the label and the keywords; all of them, in order, for no query. */
export function filterSpotlightItems(query: string, items: readonly SpotlightItem[]): SpotlightItem[] {
  if (!query) {
    return [...items];
  }

  const keys = ["label", (item: SpotlightItem) => item.keywords?.join(" ") ?? ""];

  return fuzzysort.go(query, items, { keys, limit: 0, threshold: 0 }).map(result => result.obj);
}

/**
 * What the palette shows of `all`, narrowed to `scopeId` when it names one: the matches of `query`, a group per
 * source that has some, in the order of the sources; the sources whose last read failed, those that still show what an
 * earlier one gave included; and whether one has nothing yet.
 */
export function spotlightView(all: readonly SpotlightSourceResults[], scopeId: string | null, query: string) {
  const scope = all.find(({ source }) => source.id === scopeId)?.source ?? null;
  const inScope = scope ? all.filter(({ source }) => source.id === scope.id) : all;

  const groups = inScope.flatMap(({ source, results }): SpotlightGroup[] => {
    const items = results.status === "ready" ? filterSpotlightItems(query, results.items) : [];

    return items.length > 0 ? [{ source, items }] : [];
  });

  return {
    scope,
    groups,
    failed: inScope.filter(({ results }) => hasFailed(results)).map(({ source }) => source),
    isLoading: inScope.some(({ results }) => results.status === "pending"),
  };
}

/** Whether the last read of a source failed, whatever it still shows. */
function hasFailed(results: SpotlightResults): boolean {
  switch (results.status) {
    case "pending":
      return false;
    case "ready":
      return results.readFailed;
    case "failed":
      return true;
  }
}
