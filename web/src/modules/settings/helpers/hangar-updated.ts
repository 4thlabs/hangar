/**
 * The key of `sessionStorage` that carries, over the reload that follows Hangar's update, the version the new server
 * runs: written before the reload, read and removed by the page that loads. It is the tab's alone, as the reload is.
 */
const hangarUpdatedKey = "hangar.updated";

/** Keeps, for the page the reload loads, that Hangar was updated to `version`. */
export function rememberHangarUpdated(version: string): void {
  try {
    sessionStorage.setItem(hangarUpdatedKey, version);
  } catch (failure) {
    // A storage refused, as a private window's may: the page reloads all the same, without its toast.
    console.error("keeping that Hangar was updated over the reload", failure);
  }
}

/**
 * The version Hangar was updated to, as the page before the reload kept it, and forgets it, so that it is said once;
 * `null` for a page loaded by anything else, or a storage that cannot be read.
 */
export function takeHangarUpdated(): string | null {
  try {
    const version = sessionStorage.getItem(hangarUpdatedKey);

    sessionStorage.removeItem(hangarUpdatedKey);

    return version === "" ? null : version;
  } catch (failure) {
    console.error("reading whether Hangar was updated before the reload", failure);

    return null;
  }
}
