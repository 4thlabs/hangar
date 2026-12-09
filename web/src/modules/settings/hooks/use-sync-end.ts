import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { staleAfterSync } from "#modules/settings/api/settings-queries.ts";

/**
 * Reads again what a sync may have changed once it ends, as the store's status, read each second while it runs, says
 * so: `isRunning` turning false, whichever page started it.
 */
export function useSyncEnd(isRunning: boolean) {
  const queryClient = useQueryClient();
  // The last render's `isRunning`, and whether a sync has ended, until what it made stale is read again.
  const [wasRunning, setWasRunning] = useState(isRunning);
  const [hasEnded, setHasEnded] = useState(false);

  if (wasRunning !== isRunning) {
    setWasRunning(isRunning);
    setHasEnded(!isRunning);
  }

  useEffect(() => {
    if (!hasEnded) {
      return;
    }

    const reads = staleAfterSync.map(queryKey => queryClient.invalidateQueries({ queryKey }));

    // The end is forgotten once its reads are in: the effect run again after them with no other sync, as Fast Refresh
    // does, reads nothing.
    void Promise.all(reads).then(() => setHasEnded(false));
  }, [hasEnded, queryClient]);
}
