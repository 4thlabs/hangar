import { getSpotlightAppsQueryOptions } from "#libs/api";

/** The search palette's reads of the apps. */
export const spotlightQueries = {
  /**
   * The installed apps, read from the store alone, so that the palette lists them with Docker down: only while the
   * palette is open on them, `read`, and again each time it opens. What the last read gave shows meanwhile.
   */
  apps: (read: boolean) => getSpotlightAppsQueryOptions({ query: { enabled: read } }),
};
