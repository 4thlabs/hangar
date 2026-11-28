import type { SpotlightItem } from "#modules/common/helpers/spotlight-items.ts";
import { settingsSpotlightItems } from "#modules/settings/helpers/settings-spotlight.ts";
import { m } from "#paraglide/messages.js";
import { navigationCategories } from "#routes/_app/-shell/navigations.ts";

/** The search palette's items of Hangar's own pages, each gone to on Enter: the navbar's, then the settings'. */
export function spotlightPageItems(): SpotlightItem[] {
  const go = m.common_pages_go();

  const sections = navigationCategories
    .flatMap(category => category.items)
    .map((item): SpotlightItem => ({
      id: item.href,
      label: item.label(),
      icon: { kind: "page" },
      actions: { enter: { kind: "navigate", label: go, href: item.href } },
    }));

  return [...sections, ...settingsSpotlightItems()];
}
