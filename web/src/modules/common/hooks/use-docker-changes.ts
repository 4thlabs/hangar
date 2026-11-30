import { useQueryClient, type QueryKey } from "@tanstack/react-query";
import { useRef } from "react";
import { getDockerChangesUrl, type DockerChange } from "#libs/api";
import { allDockerQueries, staleAfterDockerChange } from "#modules/common/api/docker-queries.ts";
import { useEventFeed } from "#modules/common/hooks/use-event-feed.ts";

/**
 * Reads again what the page shows of Docker when the server says it changed, rather than every so often. The page reads
 * its data, then follows the feed for the updates. The feed is closed while the tab is hidden, and connected again when
 * it is lost. Its first opening reads nothing again, as the page has just read. Each later opening, once the feed was
 * lost or the tab shown again, makes every read of Docker stale, as what changed meanwhile is not in it (#261).
 *
 * @returns Whether the feed is lost, and the page may be out of date until it is back.
 */
export function useDockerChanges() {
  const queryClient = useQueryClient();
  const invalidate = (queryKey: QueryKey) => void queryClient.invalidateQueries({ queryKey });
  // Whether the feed opened once for this component. Kept while the tab is hidden: the opening after it reads again.
  const hasOpened = useRef(false);

  const { isDown } = useEventFeed<DockerChange>(getDockerChangesUrl(), {
    // A change between the page's read and the first opening is missed: the page reads it when it mounts again.
    onOpen: () => {
      if (hasOpened.current) {
        invalidate(allDockerQueries);
      }

      hasOpened.current = true;
    },
    onItem: change => staleAfterDockerChange[change].forEach(invalidate),
  });

  return { isReconnecting: isDown };
}
