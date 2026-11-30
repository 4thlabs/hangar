import { useQueryClient, type QueryKey } from "@tanstack/react-query";
import { useRef } from "react";
import { getDockerChangesUrl, type DockerChange } from "#libs/api";
import { allDockerQueries, staleAfterDockerChange } from "#modules/common/api/docker-queries.ts";
import { useEventFeed } from "#modules/common/hooks/use-event-feed.ts";

/**
 * Reads again what the page shows of Docker when the server says it changed, rather than every so often. The page reads
 * its data, then follows the feed for the updates. The feed is closed while the tab is hidden, and connected again when
 * it is lost. Its first opening reads nothing again, as the page has just read. An opening after the feed was lost, or
 * after the tab was hidden, makes every read of Docker stale, as what changed meanwhile is not in it (#261).
 *
 * @returns Whether the feed is lost, and the page may be out of date until it is back.
 */
export function useDockerChanges() {
  const queryClient = useQueryClient();
  const invalidate = (queryKey: QueryKey) => void queryClient.invalidateQueries({ queryKey });
  // Whether a change may have been missed since the page read: the feed was lost, its first connection included, or
  // closed as the tab was hidden. Not as StrictMode closes it, before it ever opened.
  const mayHaveMissed = useRef(false);

  const { isDown } = useEventFeed<DockerChange>(getDockerChangesUrl(), {
    // Accepted gap (#261): a read made before the feed opens, the page's first or the focus's kept below, may miss a
    // change that lands before the opening. The page shows it at the next change, the next focus or mount after 15
    // seconds, or a reload.
    onOpen: () => {
      if (mayHaveMissed.current) {
        // A read already running, as the focus's once the tab is shown, is kept rather than made again.
        void queryClient.invalidateQueries({ queryKey: allDockerQueries }, { cancelRefetch: false });
      }

      mayHaveMissed.current = false;
    },
    onDown: () => {
      mayHaveMissed.current = true;
    },
    onClose: () => {
      if (document.hidden) {
        mayHaveMissed.current = true;
      }
    },
    onItem: change => staleAfterDockerChange[change].forEach(invalidate),
  });

  return { isReconnecting: isDown };
}
