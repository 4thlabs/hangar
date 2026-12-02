import { useEffect } from "react";
import { toastSuccess } from "#modules/common/components/toast.ts";
import { takeHangarUpdated } from "#modules/settings/helpers/hangar-updated.ts";
import { m } from "#paraglide/messages.js";

/**
 * Says once, as the page loads, that Hangar was updated, when the page before the reload waited for the update and
 * kept the version the new server runs; nothing for a page loaded otherwise. It renders nothing, and goes after the
 * `Toaster`, whose manager takes no toast before it listens.
 */
export function HangarUpdatedToast() {
  useEffect(() => {
    const version = takeHangarUpdated();

    if (version !== null) {
      toastSuccess(m.settings_hangar_updated(), m.settings_hangar_updated_message({ version }));
    }
  }, []);

  return null;
}
