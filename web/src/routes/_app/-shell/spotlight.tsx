import { noop, useQueryClient, type QueryClient } from "@tanstack/react-query";
import { CatchBoundary } from "@tanstack/react-router";
import { lazy, Suspense, useEffect, useState } from "react";
import { SpotlightButton } from "#modules/spotlight/components/spotlight-button.tsx";
import type { SpotlightState } from "#modules/spotlight/components/spotlight-palette.tsx";
import { useSpotlightShortcuts } from "#modules/spotlight/hooks/use-spotlight-shortcuts.ts";
import { storeQueries } from "#modules/store/api/store-queries.ts";
import { spotlightSources } from "#routes/_app/-shell/spotlight-sources.ts";

/** How long the shell waits to preload the palette where the browser has no `requestIdleCallback`, as Safari. */
const preloadDelayMs = 1000;

/**
 * The palette and its sources' items, fuzzysort and Base UI's autocomplete with them: out of what a signed-in page loads
 * before its own code, which stays within its budget (`firstLoadBudgetKb` in `vite.config.ts`).
 */
const importPalette = () => import("#routes/_app/-shell/spotlight-palette.tsx");

/** The palette's module, loading or loaded; forgotten when its load fails, so that the next one tries again. */
let paletteModule: ReturnType<typeof importPalette> | undefined;

/** The palette's module, loaded once for its preload and its first opening alike. */
function loadPalette(): ReturnType<typeof importPalette> {
  paletteModule ??= importPalette().catch((error: unknown) => {
    paletteModule = undefined;

    throw error;
  });

  return paletteModule;
}

/**
 * Loads the palette before it opens, then `mount`s it, closed, so that its first opening waits neither for its module
 * nor for React: mounted only as it opens, the lazy palette suspends, its module loaded or not, and React shows what a
 * suspended boundary holds no sooner than 300 ms after its fallback. Reads the store's apps it lists too, unless they
 * are cached and no change made them stale (`staleTime: Infinity`), so that it shows them as it opens; it reads them
 * again all the same. A failure is left to that opening, which loads or reads again and shows its own.
 */
function preloadPalette(queryClient: QueryClient, mount: () => void) {
  void loadPalette().then(mount, () => undefined);
  void queryClient.query({ ...storeQueries.apps([]), staleTime: Infinity }).catch(noop);
}

const NavbarSpotlightPalette = lazy(async () => {
  const { NavbarSpotlightPalette: palette } = await loadPalette();

  return { default: palette };
});

/**
 * The navbar's search palette, its button and its shortcuts. Mounted once: its shortcuts listen once. Its module is
 * preloaded once the shell has rendered, when the browser is idle, and as the pointer or the focus reaches its button,
 * with the apps it lists, and the palette mounted, closed, once it is loaded.
 */
export function NavbarSpotlight() {
  const queryClient = useQueryClient();
  const [state, setState] = useState<SpotlightState>({ open: false, scope: null });
  // Mounted by its preload, else by its first opening, then kept, so that it closes as it opened, with its animation.
  const [isMounted, setMounted] = useState(false);

  const open = (scope: string | null) => {
    setState({ open: true, scope });
    setMounted(true);
  };

  useSpotlightShortcuts(spotlightSources, open);
  useEffect(() => {
    const preload = () => preloadPalette(queryClient, () => setMounted(true));

    if (typeof window.requestIdleCallback !== "function") {
      const timer = window.setTimeout(preload, preloadDelayMs);

      return () => window.clearTimeout(timer);
    }

    const idle = window.requestIdleCallback(preload);

    return () => window.cancelIdleCallback(idle);
  }, [queryClient]);

  return (
    <>
      <SpotlightButton
        onOpen={() => open(null)}
        onPreload={() => preloadPalette(queryClient, () => setMounted(true))}
      />
      {isMounted && (
        // A palette that cannot load, as its chunk gone with a version of Hangar since replaced, takes nothing else
        // down: the frame stays, and the palette is gone until the page is loaded again.
        <CatchBoundary
          getResetKey={() => "palette"}
          errorComponent={() => null}
          onCatch={error => console.error("The search palette could not be shown", error)}
        >
          <Suspense fallback={null}>
            <NavbarSpotlightPalette state={state} onStateChange={setState} />
          </Suspense>
        </CatchBoundary>
      )}
    </>
  );
}
