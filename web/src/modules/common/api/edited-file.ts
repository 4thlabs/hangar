/**
 * How a file the page edits is read: `.env.global`, `hangar.yml` and an app's files. Its page's loader reads it anew at
 * each open, on the navigation alone, never from the cache (`pageRead`'s `fresh`), and the page shows that read. Not
 * when the window gets the focus back, nor once the network is back, which would load the file over what is being
 * typed.
 *
 * Kept for 5 seconds once its page goes, against the client's default, which keeps a read until the page is reloaded:
 * the file may hold secrets, as `.env.global`'s variables, an app's `.env` or `hangar.yml`'s hashes. Not 0: Query
 * drops a read that no component observes as soon as it is read, and the loader's read must last until its page
 * mounts.
 */
export const editedFile = {
  gcTime: 5_000,
  refetchOnWindowFocus: false,
  refetchOnReconnect: false,
} as const;
