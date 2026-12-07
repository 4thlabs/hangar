/**
 * How a file the page edits is read: `.env.global`, `hangar.yml` and an app's files. Its page's loader reads it anew at
 * each open, on the navigation alone, never from the cache (`pageRead`'s `fresh`), and the page shows that read. Not
 * when the window gets the focus back, nor once the network is back, which would load the file over what is being
 * typed.
 *
 * Dropped as soon as nothing observes it, once its page goes, against the client's default, which keeps a read until
 * the page is reloaded: the file may hold secrets, as `.env.global`'s variables, an app's `.env` or `hangar.yml`'s
 * hashes. A read nothing observes is dropped as it ends too: the loader keeps its own until its page mounts
 * (`keptUntilRead`).
 */
export const editedFile = {
  gcTime: 0,
  refetchOnWindowFocus: false,
  refetchOnReconnect: false,
} as const;
