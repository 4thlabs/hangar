import { lazy, Suspense, useState } from "react";
import { SpotlightButton } from "#modules/spotlight/components/spotlight-button.tsx";
import type { SpotlightState } from "#modules/spotlight/components/spotlight-palette.tsx";
import { useSpotlightShortcuts } from "#modules/spotlight/hooks/use-spotlight-shortcuts.ts";
import { spotlightSources } from "#routes/_app/-shell/spotlight-sources.ts";

/**
 * The palette and its sources' items, loaded at its first opening, fuzzysort and Base UI's autocomplete with them:
 * what a signed-in page loads before its own code stays within its budget (`firstLoadBudgetKb` in `vite.config.ts`).
 */
const NavbarSpotlightPalette = lazy(async () => {
  const { NavbarSpotlightPalette: palette } = await import("#routes/_app/-shell/spotlight-palette.tsx");

  return { default: palette };
});

/** The navbar's search palette, its button and its shortcuts. Mounted once: its shortcuts listen once. */
export function NavbarSpotlight() {
  const [state, setState] = useState<SpotlightState>({ open: false, scope: null });
  // Kept once loaded, so that it closes as it opened, with its animation.
  const [isLoaded, setLoaded] = useState(false);

  const open = (scope: string | null) => {
    setState({ open: true, scope });
    setLoaded(true);
  };

  useSpotlightShortcuts(spotlightSources, open);

  return (
    <>
      <SpotlightButton onOpen={() => open(null)} />
      {isLoaded && (
        <Suspense fallback={null}>
          <NavbarSpotlightPalette state={state} onStateChange={setState} />
        </Suspense>
      )}
    </>
  );
}
