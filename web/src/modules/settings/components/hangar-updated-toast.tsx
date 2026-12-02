import { useEffect } from "react";
import { toastSuccess } from "#modules/common/components/toast.ts";
import { takeHangarUpdated } from "#modules/settings/helpers/hangar-updated.ts";
import { m } from "#paraglide/messages.js";

/**
 * Says once, as the page loads, that Hangar was updated, when the page before the reload saw the server the update
 * created, within the wait's minute; nothing for a page loaded otherwise. It reads nothing. It renders nothing, and
 * goes after the `Toaster`, whose manager takes no toast before it listens.
 */
export function HangarUpdatedToast() {
  useEffect(() => {
    if (takeHangarUpdated()) {
      toastSuccess(m.settings_hangar_updated());
    }
  }, []);

  return null;
}
