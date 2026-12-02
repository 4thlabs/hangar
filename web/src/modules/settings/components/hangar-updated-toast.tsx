import { useQueryClient, type QueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import { toastSuccess } from "#modules/common/components/toast.ts";
import { toast } from "#modules/common/ui/toast.tsx";
import { readSelfUpdate } from "#modules/settings/api/settings-queries.ts";
import { takeHangarUpdated } from "#modules/settings/helpers/hangar-updated.ts";
import { lastHangarUpdate } from "#modules/settings/helpers/wait-for-hangar.ts";
import { m } from "#paraglide/messages.js";

/**
 * Says once, as the page loads, how Hangar's update ended, when the page before the reload waited for it and kept the
 * version the new server runs; nothing for a page loaded otherwise. It renders nothing, and goes after the `Toaster`,
 * whose manager takes no toast before it listens.
 */
export function HangarUpdatedToast() {
  const queryClient = useQueryClient();

  useEffect(() => {
    const version = takeHangarUpdated();

    if (version !== null) {
      sayHowHangarWasUpdated(queryClient, version);
    }
  }, [queryClient]);

  return null;
}

/**
 * Says how the update that recreated Hangar ended, as the new server tells it: a new server alone does not say that
 * the update went through, as one restarted after a failed pull is new too, and every `edge` build has the same
 * version. Nothing is said when the server cannot tell.
 */
function sayHowHangarWasUpdated(queryClient: QueryClient, version: string): void {
  lastHangarUpdate(signal => readSelfUpdate(queryClient, signal)).then(
    last => {
      switch (last) {
        case "succeeded":
          toastSuccess(m.settings_hangar_updated(), m.settings_hangar_updated_message({ version }));

          return;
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
    },
    (failure: unknown) => console.error("saying how Hangar's update ended", failure),
  );
}
