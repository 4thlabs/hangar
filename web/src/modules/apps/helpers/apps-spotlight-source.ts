import type { SpotlightSource } from "#modules/common/helpers/spotlight-items.ts";
import { m } from "#paraglide/messages.js";

// Apart from its items, which are loaded with the palette: the shortcuts read the source as the page loads.

/** The installed apps, to open in a new tab or to look at in Hangar. */
export const appsSpotlightSource: SpotlightSource = {
  id: "apps",
  label: m.apps_spotlight_label,
  prefix: "@",
  shortcut: { key: "a", alt: true },
};
