import { useQueryClient, type QueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import { toastSuccess } from "#modules/common/components/toast.ts";
import { toast } from "#modules/common/ui/toast.tsx";
import { readSelfUpdate, readServerVersion } from "#modules/settings/api/settings-queries.ts";
import { takeHangarUpdated } from "#modules/settings/helpers/hangar-updated.ts";
import { hangarUpdateAfterReload } from "#modules/settings/helpers/wait-for-hangar.ts";
import { m } from "#paraglide/messages.js";

/**
 * Says once, as the page loads, how Hangar's update ended, when the page before the reload waited for it, within the
 * wait's minute; nothing for a page loaded otherwise. It renders nothing, and goes after the `Toaster`, whose manager
 * takes no toast before it listens.
 */
export function HangarUpdatedToast() {
  const queryClient = useQueryClient();

  useEffect(() => {
    if (takeHangarUpdated()) {
      sayHowHangarWasUpdated(queryClient);
    }
  }, [queryClient]);

  return null;
}

/**
 * Says how the update ended, as the server that answers tells it: "Hangar was updated" only when the update created it
 * and succeeded, its version read from `/health` for the words alone. Nothing is said when the server cannot tell.
 */
function sayHowHangarWasUpdated(queryClient: QueryClient): void {
  void hangarUpdateAfterReload(signal => readSelfUpdate(queryClient, signal))
    .then(async ended => {
      switch (ended) {
        case "updated": {
          const version = await readServerVersion(queryClient);

          toastSuccess(m.settings_hangar_updated(), m.settings_hangar_updated_message({ version }));

          return;
        }

        case "failed":
          toast.add({
            type: "error",
            title: m.settings_hangar_failed(),
            description: m.settings_hangar_failed_message(),
          });

          return;
        case undefined:
          return;
      }
    })
    .catch((failure: unknown) => console.error("saying how Hangar's update ended", failure));
}
