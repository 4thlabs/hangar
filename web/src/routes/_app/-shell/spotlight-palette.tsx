import { useAppsSpotlight } from "#modules/apps/hooks/use-apps-spotlight.ts";
import type { SpotlightSourceResults } from "#modules/common/helpers/spotlight-items.ts";
import { SpotlightPalette, type SpotlightState } from "#modules/spotlight/components/spotlight-palette.tsx";
import { spotlightPageItems } from "#routes/_app/-shell/spotlight-pages.ts";
import { pagesSpotlightSource } from "#routes/_app/-shell/spotlight-sources.ts";

type NavbarSpotlightPaletteProps = {
  state: SpotlightState;
  onStateChange: (state: SpotlightState) => void;
};

/**
 * The palette on its two sources: the installed apps, which the server reads from the store while it is open, and
 * Hangar's own pages.
 */
export function NavbarSpotlightPalette({ state, onStateChange }: NavbarSpotlightPaletteProps) {
  const apps = useAppsSpotlight(state.open);

  const sources: SpotlightSourceResults[] = [
    apps,
    { source: pagesSpotlightSource, results: { status: "ready", items: spotlightPageItems() } },
  ];

  return <SpotlightPalette state={state} onStateChange={onStateChange} sources={sources} />;
}
