import type { SpotlightItem } from "#modules/common/helpers/spotlight-items.ts";
import { settingsLabels } from "#modules/settings/helpers/settings-labels.ts";
import { settingsTabs } from "#modules/settings/helpers/settings-tab.ts";
import { m } from "#paraglide/messages.js";

/** The search palette's items of the settings: each tab of `/settings`, by its hash, and the user's settings. */
export function settingsSpotlightItems(): SpotlightItem[] {
  const go = m.common_pages_go();

  const tabs = settingsTabs.map((tab): SpotlightItem => ({
    id: `/settings#${tab}`,
    label: m.settings_spotlight_tab({ tab: settingsLabels.tabs[tab]() }),
    icon: { kind: "settings" },
    actions: { enter: { kind: "navigate", label: go, href: `/settings#${tab}` } },
  }));

  return [
    ...tabs,
    {
      id: "/user/settings",
      label: m.settings_spotlight_user_settings(),
      icon: { kind: "user" },
      actions: { enter: { kind: "navigate", label: go, href: "/user/settings" } },
    },
  ];
}
