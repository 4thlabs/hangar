import { hangarWaitMs } from "#modules/settings/helpers/wait-for-hangar.ts";

/**
 * The key of `sessionStorage` that carries, over the reload that follows Hangar's update, when the page before it
 * reloaded: written before the reload, read and removed by the page that loads. It is the tab's alone, as the reload
 * is.
 */
const hangarUpdatedKey = "hangar.updated";

/** Keeps, for the page the reload loads, that it follows Hangar's update, and when. */
export function rememberHangarUpdated(): void {
  try {
    sessionStorage.setItem(hangarUpdatedKey, String(Date.now()));
  } catch (failure) {
    // A storage refused, as a private window's may: the page reloads all the same, without its toast.
    console.error("keeping that Hangar was updated over the reload", failure);
  }
}

/**
 * Whether the page loads after the reload that followed Hangar's update, and forgets it, so that it is said once. A key
 * older than the wait's minute is not: the reload landed on a proxy's page, and Hangar loads later, from anything else.
 * `false` too for a storage that cannot be read.
 */
export function takeHangarUpdated(): boolean {
  try {
    const writtenAt = Number(sessionStorage.getItem(hangarUpdatedKey) ?? Number.NaN);

    sessionStorage.removeItem(hangarUpdatedKey);

    const age = Date.now() - writtenAt;

    return age >= 0 && age <= hangarWaitMs;
  } catch (failure) {
    console.error("reading whether Hangar was updated before the reload", failure);

    return false;
  }
}
