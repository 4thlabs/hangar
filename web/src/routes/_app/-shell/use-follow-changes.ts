import { hashKey, useQueryClient, type QueryCache, type QueryClient } from "@tanstack/react-query";
import { useRouteContext, useRouter } from "@tanstack/react-router";
import { useRef, useSyncExternalStore } from "react";
import { getChangesFollowUrl, getSwarmViewQueryKey, type Change, type Follow, type ShownCard } from "#libs/api";
import { followedShown, followQueries, type Shown } from "#modules/common/api/follow-queries.ts";
import { useEventFeed } from "#modules/common/hooks/use-event-feed.ts";
import { staleAfter } from "./stale-after.ts";

/** One opening of the stream, and what it told so far, each value by its mark's key. */
type Opening = {
  /**
   * The values whose state it reads again, as what changed during a gap is in no change: every value it follows when
   * it opens after a gap, then those an opening after a gap closed on before it told their state, else none.
   */
  owed: Set<string>;
  /** The values whose state it told: the first event of each value is its state, the next ones its changes. */
  stated: Set<string>;
};

/**
 * Follows what the page shows, on one stream for the tab, `POST /api/follow`, and reads each value again as the server
 * says it changed (#267). The stream is told what the page shows by the queries active in the cache: each card shown,
 * and the swarm while a page shows it; the server tells the Docker values to every stream. It opens again as that
 * changes, and its first events are the state of each value, which set the marks and read nothing: the page read what
 * it shows as it loaded, once (#261). Only a stream opened after a gap, as it was lost or the tab hidden, reads again,
 * by that state, what the page shows, as a change may have come meanwhile; one opened for a new body, as cards mount or
 * the page changes, is no gap. A value whose reload fails keeps what it showed, with its mark (`DisconnectedMark`), and
 * is read again once a reload succeeds. A stream the server refuses with a 401 goes to `/login`, as any read refused
 * so.
 */
export function useFollowChanges() {
  const queryClient = useQueryClient();
  const queryCache = queryClient.getQueryCache();
  const router = useRouter();
  const { session } = useRouteContext({ from: "/_app" });
  const hasGap = useRef(false);
  const opening = useRef<Opening>({ owed: new Set(), stated: new Set() });

  const body = useSyncExternalStore(
    onChange => queryCache.subscribe(onChange),
    () => JSON.stringify(followOf(queryCache)),
  );

  useEventFeed<Change>(
    getChangesFollowUrl(),
    {
      onItem: change => tell(queryClient, change, opening.current),
      onOpen: () => {
        const follows = followedShown(followOf(queryCache)).map(shown => markOf(shown));
        const owed = hasGap.current ? follows : follows.filter(key => opening.current.owed.has(key));

        opening.current = { owed: new Set(owed), stated: new Set() };
        hasGap.current = false;
      },
      onDown: () => {
        hasGap.current = true;
      },
      // Closed for a hidden tab, not for a new body: what changes while nobody reads it is in no change.
      onClose: () => {
        hasGap.current ||= document.hidden;
      },
      onUnauthorized: () => session.signedOut(router),
    },
    body,
  );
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
  const cards = new Map<string, ShownCard>();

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

/** The key of `shown`'s mark, hashed, by which an opening knows the values it told. */
function markOf(shown: Shown): string {
  return hashKey(followQueries.failing(shown).queryKey);
}

/**
 * Keeps what `change` says of its value: whether its last reload failed, and, when none did, its reads made stale but
 * for its state at an opening it does not owe. A read that runs is cancelled and made again, so that it does not end
 * on the value before the change; TanStack cancels it only when its query has data, so a first read, or a prefetch,
 * which no page observes, is made stale again once it settles, as it would end on that value with nothing after.
 */
function tell(queryClient: QueryClient, { failing, ...shown }: Change, opening: Opening) {
  const mark = markOf(shown);
  const isState = !opening.stated.has(mark);
  const isOwed = opening.owed.delete(mark);

  opening.stated.add(mark);
  queryClient.setQueryData(followQueries.failing(shown).queryKey, failing);

  if (failing || (isState && !isOwed)) {
    return;
  }

  for (const queryKey of staleAfter(shown)) {
    for (const query of queryClient.getQueryCache().findAll({ queryKey, fetchStatus: "fetching" })) {
      if (query.state.data === undefined || !query.isActive()) {
        const again = () => void queryClient.invalidateQueries({ queryKey: query.queryKey, exact: true });

        void query.promise?.then(again, again);
      }
    }

    void queryClient.invalidateQueries({ queryKey });
  }
}
