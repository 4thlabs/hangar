import { createContext, use, useSyncExternalStore } from "react";
import type { Preferences, UserPreferences } from "#libs/preferences";

/** The page's `Preferences`, which `AppProviders` hands down from `createPage`. */
export const PreferencesContext = createContext<Preferences | null>(null);

/** The user's preferences, rendered again on each change `Preferences.set` makes. */
export function usePreferences(): UserPreferences {
  const preferences = usePagePreferences();

  return useSyncExternalStore(
    listener => preferences.subscribe(listener),
    () => preferences.current,
  );
}

/** Changes the preferences a change names: written to their cookies, and applied at once wherever they are read. */
export function useSetPreferences(): (change: Partial<UserPreferences>) => void {
  const preferences = usePagePreferences();

  return change => preferences.set(change);
}

/** The page's `Preferences`. */
function usePagePreferences(): Preferences {
  const preferences = use(PreferencesContext);

  if (!preferences) {
    throw new Error("usePreferences is called outside AppProviders, which hands down the page's Preferences");
  }

  return preferences;
}
