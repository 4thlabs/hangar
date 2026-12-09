import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { staleAfterSync } from "#modules/settings/api/settings-queries.ts";

/**
 * Reads again what a sync may have changed once it ends, as the store's status, read each second while it runs, says
 * so: `isRunning` turning false, whichever page started it.
 */
export function useSyncEnd(isRunning: boolean) {
  const queryClient = useQueryClient();
  // The last render's `isRunning`, and whether its last change was a sync's end.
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

    for (const queryKey of staleAfterSync) {
      void queryClient.invalidateQueries({ queryKey });
    }
  }, [hasEnded, queryClient]);
}
