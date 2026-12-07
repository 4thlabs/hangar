/**
 * How a file the page edits is read: `.env.global`, `hangar.yml` and an app's files. Its page's loader reads it anew at
 * each open, on the navigation alone, never from the cache (`pageRead`'s `fresh`), and the page shows that read. Not
 * when the window gets the focus back, nor once the network is back, which would load the file over what is being
 * typed.
 *
 * Kept as any read is, until the page is reloaded (the client's `gcTime`, #255), the maintainer's decision (#356): the
 * next open reads it anew all the same, and a read that fails then shows its failure, never that copy.
 */
export const editedFile = {
  refetchOnWindowFocus: false,
  refetchOnReconnect: false,
} as const;
