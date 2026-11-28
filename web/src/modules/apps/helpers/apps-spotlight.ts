import type { SpotlightApp } from "#libs/api";
import type { SpotlightAction, SpotlightItem } from "#modules/common/helpers/spotlight-items.ts";
import { m } from "#paraglide/messages.js";

/**
 * The search palette's items of `apps`, which the server sends by name. Each opens its app first, since that is what a
 * search for it is usually for, then its page, and its editor on Ctrl/⌘+Shift. An app the reverse proxy does not serve
 * (a database, a VPN sidecar) has nothing to open: Enter goes to its page.
 */
export function appsSpotlightItems(apps: readonly SpotlightApp[]): SpotlightItem[] {
  return apps.map(app => ({
    id: app.id,
    label: app.name,
    keywords: [app.id],
    ...(app.icon ? { icon: { kind: "image", url: app.icon } as const } : {}),
    actions: appActions(app),
  }));
}

/** What each key does on `app`. */
function appActions(app: SpotlightApp): SpotlightItem["actions"] {
  const page: SpotlightAction = { kind: "navigate", label: m.apps_spotlight_view_page(), href: `/apps/${app.id}` };
  const edit: SpotlightAction = { kind: "navigate", label: m.apps_spotlight_edit(), href: `/store/${app.id}/edit` };

  if (!app.url) {
    return { enter: page, modShift: edit };
  }

  return { enter: { kind: "open", label: m.apps_spotlight_open(), url: app.url }, mod: page, modShift: edit };
}
