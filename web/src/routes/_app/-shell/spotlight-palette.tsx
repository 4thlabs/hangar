import { useQuery } from "@tanstack/react-query";
import { appsSpotlightSource } from "#modules/apps/helpers/apps-spotlight-source.ts";
import { appsSpotlightResults } from "#modules/apps/helpers/apps-spotlight.ts";
import type { SpotlightSourceResults } from "#modules/common/helpers/spotlight-items.ts";
import { SpotlightPalette, type SpotlightState } from "#modules/spotlight/components/spotlight-palette.tsx";
import { storeQueries } from "#modules/store/api/store-queries.ts";
import { spotlightPageItems } from "#routes/_app/-shell/spotlight-pages.ts";
import { pagesSpotlightSource } from "#routes/_app/-shell/spotlight-sources.ts";

type NavbarSpotlightPaletteProps = {
  state: SpotlightState;
  onStateChange: (state: SpotlightState) => void;
};

/**
 * The palette on its two sources: the installed apps, of the store's read of every app, and Hangar's own pages. The
 * store reads its apps from its folder alone, so that the palette lists them with Docker down. Its preload reads them
 * first, and they are read again while the palette is open on them, alone or with the pages, at each opening; the
 * store page's read is the same, so that what it read shows at once, and an install or an uninstall reads them again.
 */
export function NavbarSpotlightPalette({ state, onStateChange }: NavbarSpotlightPaletteProps) {
  const read = state.open && (state.scope === null || state.scope === appsSpotlightSource.id);
  const { data, isError, isFetching } = useQuery({ ...storeQueries.apps([]), enabled: read });

  const sources: SpotlightSourceResults[] = [
    appsSpotlightResults({ apps: data?.apps, isError, isFetching }),
    { source: pagesSpotlightSource, results: { status: "ready", items: spotlightPageItems(), readFailed: false } },
  ];

  return <SpotlightPalette state={state} onStateChange={onStateChange} sources={sources} />;
}
