import { appsSpotlightSource } from "#modules/apps/helpers/apps-spotlight-source.ts";
import type { SpotlightSource } from "#modules/common/helpers/spotlight-items.ts";
import { m } from "#paraglide/messages.js";

// The palette's sources, which its shortcuts read as the page loads: their items are loaded with the palette.

/** Hangar's own pages: the navbar's, each settings tab, and the user's settings. Known here, nothing to read. */
export const pagesSpotlightSource: SpotlightSource = {
  id: "pages",
  label: m.common_pages_label,
  prefix: "/",
  shortcut: { key: "p", alt: true },
};

/** Every source of the palette, in the order its groups show. */
export const spotlightSources: readonly SpotlightSource[] = [appsSpotlightSource, pagesSpotlightSource];
