/** A location of the page's history, as its blockers take it. */
type PageLocation = {
  href: string;
  pathname: string;
  search: string;
  hash: string;
  state: { __TSR_index: number; key?: string; __TSR_key?: string };
};

/** A blocker of the page's history: true when it keeps the page where it is. */
type PageBlocker = {
  blockerFn: (args: { currentLocation: PageLocation; nextLocation: PageLocation; action: "REPLACE" }) => unknown;
};

/**
 * What `mayLeave` needs of the page's history, the router's: where the page is, and the blockers its guards registered.
 * The router's own history fits it, which `tsc` checks where it is given.
 */
export type GuardedHistory = {
  location: PageLocation;
  _getBlockers: () => readonly PageBlocker[];
};

/**
 * Asks the page's guards whether it may leave for `href`, a path, in place of where it is, as the router asks them
 * before a navigation: false once one keeps the page, as an editor with unsaved files does on Stay. A guard that asks
 * the user resolves once they answered. The router's own loop, which this one copies, reads the blockers through
 * `_getBlockers()`, which TanStack's history has no public name for: this is the one place that reads it.
 */
export async function mayLeave(history: GuardedHistory, href: string): Promise<boolean> {
  // A path, read against any origin.
  const next = new URL(href, "http://page.invalid");

  const nextLocation: PageLocation = {
    href,
    pathname: next.pathname,
    search: next.search,
    hash: next.hash,
    state: { __TSR_index: history.location.state.__TSR_index },
  };

  for (const blocker of history._getBlockers()) {
    if (await blocker.blockerFn({ currentLocation: history.location, nextLocation, action: "REPLACE" })) {
      return false;
    }
  }

  return true;
}
