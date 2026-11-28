import type { StoreApp } from "#libs/api";
import { appsSpotlightSource } from "#modules/apps/helpers/apps-spotlight-source.ts";
import type {
  SpotlightAction,
  SpotlightItem,
  SpotlightSourceResults,
} from "#modules/common/helpers/spotlight-items.ts";
import { m } from "#paraglide/messages.js";

/** What the read of the store's apps gave: its apps, once read; whether its last read failed; whether it reads again. */
export type StoreAppsRead = {
  apps: readonly StoreApp[] | undefined;
  isError: boolean;
  isFetching: boolean;
};

/**
 * The installed apps, as the search palette's source, from the read of every app of the store. The apps of the last
 * read stay listed when a later one fails, which is told beside them, but not while they are read again: the query
 * keeps its error until a read succeeds.
 */
export function appsSpotlightResults({ apps, isError, isFetching }: StoreAppsRead): SpotlightSourceResults {
  if (apps) {
    return {
      source: appsSpotlightSource,
      results: { status: "ready", items: appsSpotlightItems(apps), readFailed: isError && !isFetching },
    };
  }

  return { source: appsSpotlightSource, results: { status: isError ? "failed" : "pending" } };
}

/**
 * The search palette's items of the installed apps of `apps`, by name whatever its case, then by id for two of one
 * name. Each opens its app first, since that is what a search for it is usually for, then its page, and its editor on
 * Ctrl/⌘+Shift. An app the reverse proxy does not serve (a database, a VPN sidecar) has nothing to open: Enter goes to
 * its page.
 */
export function appsSpotlightItems(apps: readonly StoreApp[]): SpotlightItem[] {
  return apps
    .filter(app => app.installed)
    .sort(byName)
    .map(app => ({
      id: app.id,
      label: app.name,
      keywords: [app.id],
      ...(app.icon ? { icon: { kind: "image", url: app.icon } as const } : {}),
      actions: appActions(app),
    }));
}

/** The order of `left` and `right` by name whatever its case, then by id. */
function byName(left: StoreApp, right: StoreApp): number {
  return compareText(left.name.toLowerCase(), right.name.toLowerCase()) || compareText(left.id, right.id);
}

/** The order of `left` and `right` by their code units, as the server sorts text. */
function compareText(left: string, right: string): number {
  if (left === right) {
    return 0;
  }

  return left < right ? -1 : 1;
}

/** What each key does on `app`. */
function appActions(app: StoreApp): SpotlightItem["actions"] {
  const page: SpotlightAction = { kind: "navigate", label: m.apps_spotlight_view_page(), href: `/apps/${app.id}` };
  const edit: SpotlightAction = { kind: "navigate", label: m.apps_spotlight_edit(), href: `/store/${app.id}/edit` };

  if (!app.url) {
    return { enter: page, modShift: edit };
  }

  return { enter: { kind: "open", label: m.apps_spotlight_open(), url: app.url }, mod: page, modShift: edit };
}
