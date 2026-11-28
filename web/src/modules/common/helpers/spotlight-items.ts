// What the search palette lists, as each module's source gives it: its items, what each key does on one, and the
// source they come from. The palette, which carries them out, is the `spotlight` module's.

/** What picking a result does: data rather than a callback, carried out by the palette alone. */
export type SpotlightAction =
  { kind: "navigate"; label: string; href: string } | { kind: "open"; label: string; url: string };

/** The keys that pick an item's action: Enter alone, with Ctrl/⌘, with Ctrl/⌘ and Shift. */
export type SpotlightActionKey = "enter" | "mod" | "modShift";

/** What each key does on an item. A key with no action of its own does what Enter does. */
export type SpotlightItemActions = { enter: SpotlightAction } & Partial<Record<SpotlightActionKey, SpotlightAction>>;

/** What an item shows before its label: an app's image, or the symbol of a page of Hangar's. */
export type SpotlightIcon = { kind: "image"; url: string } | { kind: "page" } | { kind: "settings" } | { kind: "user" };

/** One result of a source. */
export type SpotlightItem = {
  id: string;
  label: string;
  /** Matched along with the label, as an app's id where its display name differs. */
  keywords?: readonly string[];
  icon?: SpotlightIcon;
  actions: SpotlightItemActions;
};

/** A key combination. `mod` is ⌘ on Apple devices and Ctrl elsewhere. */
export type SpotlightShortcut = {
  /** `KeyboardEvent.key`, lowercase. */
  key: string;
  mod?: boolean;
  shift?: boolean;
  alt?: boolean;
};

/** Where results come from. Each one can be searched alone, by its shortcut or its prefix. */
export type SpotlightSource = {
  id: string;
  /** The heading of its group of results. */
  label: () => string;
  /** Typed first in the field, it narrows the search to this source. */
  prefix: string;
  /** Opens the palette narrowed to this source. */
  shortcut: SpotlightShortcut;
};

/**
 * What a source has to show: nothing yet; its items, and whether the read again of them failed, which keeps them; or
 * nothing, as its read failed.
 */
export type SpotlightResults =
  | { status: "pending" }
  | { status: "ready"; items: readonly SpotlightItem[]; readFailed: boolean }
  | { status: "failed" };

/** A source and what it has to show. */
export type SpotlightSourceResults = { source: SpotlightSource; results: SpotlightResults };
