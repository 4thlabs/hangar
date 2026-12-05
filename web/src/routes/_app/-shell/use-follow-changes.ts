import { hashKey, useQueryClient, type Query, type QueryCache, type QueryClient } from "@tanstack/react-query";
import { useRouteContext, useRouter } from "@tanstack/react-router";
import { useSyncExternalStore } from "react";
import { getChangesFollowUrl, getSwarmViewQueryKey, type Change, type Follow, type ShownCardInput } from "#libs/api";
import { followedShown, followQueries, shownOf, type Shown } from "#modules/common/api/follow-queries.ts";
import type { VersionedAnswer } from "#modules/common/api/value-read.ts";
import { useEventFeed } from "#modules/common/hooks/use-event-feed.ts";
import { staleAfter } from "./stale-after.ts";

/**
 * Follows what the page shows, on one stream for the tab, `POST /api/follow`, and reads a value again when the server
 * says it changed (#267). The stream is told what the page shows by the queries active in the cache: each card shown,
 * and the swarm while a page shows it; the server tells the Docker values to every stream. It opens again as that
 * changes. Each event, its first ones the state of each value as it opens, says the version the server keeps of a
 * value, and each read the page holds says the version of each value it was built from: a read whose version differs
 * from the one told is read again, once it no longer fetches, and one equal to it is not. TanStack does not read them
 * again on its own as the tab is shown or the network is back (`valueRead`). So a page reads each value once per load,
 * and after a gap, the stream lost, the tab hidden or the network gone, only what changed meanwhile. A value whose
 * route fails keeps what it showed, with its mark (`DisconnectedMark`). A stream the server refuses with a 401 goes to
 * `/login`, as any read refused so; with another 4xx, which its body would get again, every value it follows shows its
 * mark, and the body is posted again only as it changes or the tab is shown again.
 */
export function useFollowChanges() {
  const queryClient = useQueryClient();
  const queryCache = queryClient.getQueryCache();
  const router = useRouter();
  const { session } = useRouteContext({ from: "/_app" });

  const body = useSyncExternalStore(
    onChange => queryCache.subscribe(onChange),
    () => JSON.stringify(followOf(queryCache)),
  );

  useEventFeed<Change>(
    getChangesFollowUrl(),
    {
      onItem: change => tell(queryClient, change),
      onUnauthorized: () => session.signedOut(router),
      onRefused: () => refused(queryClient),
    },
    body,
  );
}

/**
 * Marks every value the page follows as failing, as the server refused its body: no stream tells them, and the body
 * is posted again only as it changes or the tab is shown again, when the next stream tells their state.
 */
function refused(queryClient: QueryClient) {
  for (const shown of followedShown(followOf(queryClient.getQueryCache()))) {
    queryClient.setQueryData(followQueries.of(shown).queryKey, { failing: true, version: null });
  }
}

/**
 * The most cards a body names, as the server takes them (`Follow::MOST_CARDS`): it refuses a body with more, which
 * would leave the page with no stream at all, where past these the cards alone are not followed.
 */
const mostCards = 100;

/**
 * What the page follows, as the stream's body: the cards of the active queries, each once, in one order, the first
 * `mostCards` of them, and whether the swarm is shown. The same for the same set of values, so that the stream opens
 * again only when it changes.
 */
function followOf(queryCache: QueryCache): Follow {
  const cards = new Map<string, ShownCardInput>();

  for (const query of queryCache.findAll({ type: "active" })) {
    const card = query.meta?.followed;

    if (card !== undefined) {
      cards.set(JSON.stringify(card), card);
    }
  }

  const swarm = queryCache.findAll({ queryKey: getSwarmViewQueryKey(), exact: true, type: "active" }).length > 0;

  return {
    cards: [...cards.keys()]
      .sort()
      .slice(0, mostCards)
      .flatMap(key => cards.get(key) ?? []),
    swarm,
  };
}

/** Keeps what `change` says of its value, and compares each read `staleAfter` names with the version it told. */
function tell(queryClient: QueryClient, change: Change) {
  const shown = shownOf(change);

  queryClient.setQueryData(followQueries.of(shown).queryKey, { failing: change.failing, version: change.version });

  for (const filters of staleAfter(shown)) {
    for (const query of queryClient.getQueryCache().findAll(filters)) {
      void compare(queryClient, query, shown);
    }
  }
}

/**
 * Reads `query` again when the version it holds of `shown` differs from the one the stream told last, once it no
 * longer fetches: a read that ran as the change came is compared with what it answered. A read that holds no version
 * of it, as one with no data or in error, differs; a value the server serves none of, told with no version, reads
 * nothing.
 */
async function compare(queryClient: QueryClient, query: Query, shown: Shown) {
  for (let read = query.promise; query.state.fetchStatus === "fetching" && read; read = query.promise) {
    // Its end alone matters here, answered or failed: a failure is the query's own, which its region shows.
    await Promise.allSettled([read]);
  }

  const told = queryClient.getQueryData(followQueries.of(shown).queryKey)?.version;

  if (told != null && heldVersion(query, shown) !== told) {
    await queryClient.invalidateQueries({ queryKey: query.queryKey, exact: true });
  }
}

/**
 * The version of `shown` a read holds, that of what the page shows: none for a read in error, which shows its error
 * though TanStack keeps its last data, as for a read with no data (the maintainer's decision of 2026-12-05).
 */
function heldVersion(query: Query, shown: Shown): string | undefined {
  return query.state.status === "error" ? undefined : versionOf(query.state.data, shown);
}

/** The version of `shown` a read's answer was built from, as its `versions` say; none for any other data. */
function versionOf(data: unknown, shown: Shown): string | undefined {
  if (!isVersioned(data)) {
    return undefined;
  }

  const key = hashKey(followQueries.of(shown).queryKey);

  return data.versions.find(each => hashKey(followQueries.of(shownOf(each)).queryKey) === key)?.version;
}

/**
 * Whether `data`, which the cache holds of any read, is the answer of a read a follow stream tells the changes of:
 * those `staleAfter` names are, by their routes, and their versions are as the contract types them.
 */
function isVersioned(data: unknown): data is VersionedAnswer<unknown> {
  return typeof data === "object" && data !== null && "versions" in data && Array.isArray(data.versions);
}
