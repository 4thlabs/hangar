/** A list of paths, as `compose.yml and config/settings.yml`. */
const pathList = new Intl.ListFormat("en", { type: "conjunction" });

/** The unsaved files of an editor, named in the order of their paths, as one list. */
export function unsavedPathsText(paths: ReadonlySet<string>): string {
  return pathList.format([...paths].sort());
}
