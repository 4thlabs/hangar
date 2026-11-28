import type {
  SpotlightAction,
  SpotlightActionKey,
  SpotlightItem,
  SpotlightShortcut,
  SpotlightSource,
} from "#modules/common/helpers/spotlight-items.ts";

// The search palette's rules, apart from its component, so that they are tested without a DOM: its shortcuts, read as
// each platform types them, its prefixes, and the action each key picks. What it shows of a search is in
// `spotlight-view.ts`, loaded with the palette.

/** The keys a shortcut is spelled with, and the one `mod` stands for. */
export type SpotlightPlatform = "apple" | "other";

/**
 * The character each physical key types on the active layout, by `KeyboardEvent.code`: what
 * `navigator.keyboard.getLayoutMap()` resolves to. Chromium only, and absent from TypeScript's DOM types.
 */
export type SpotlightKeyboardLayout = { get: (code: string) => string | undefined };

/** A key press, as far as a shortcut goes. */
export type SpotlightKeyEvent = Pick<KeyboardEvent, "key" | "code" | "metaKey" | "ctrlKey" | "shiftKey" | "altKey">;

/** A key press or a click, as far as picking an action goes. */
export type SpotlightPickEvent = Pick<KeyboardEvent, "metaKey" | "ctrlKey" | "shiftKey">;

declare global {
  interface Navigator {
    /** The Keyboard API: no `@types` package carries it, and TypeScript's DOM types only hold what two engines ship. */
    readonly keyboard?: { getLayoutMap: () => Promise<SpotlightKeyboardLayout> };
  }
}

/** Opens the palette on every source. */
export const spotlightShortcut: SpotlightShortcut = { key: "k", mod: true };

/** The keys that pick an action, in the order the footer lists them, each as the platform spells it. */
export const spotlightActionKeys: readonly { name: SpotlightActionKey; shortcut: SpotlightShortcut }[] = [
  { name: "enter", shortcut: { key: "↵" } },
  { name: "mod", shortcut: { key: "↵", mod: true } },
  { name: "modShift", shortcut: { key: "↵", mod: true, shift: true } },
];

const appleUserAgent = /Mac|iPhone|iPad|iPod/;

const textFields = "input, textarea, select, [contenteditable]:not([contenteditable='false'])";

const modifierSymbols: Record<SpotlightPlatform, { mod: string; shift: string; alt: string }> = {
  apple: { mod: "⌘", shift: "⇧", alt: "⌥" },
  other: { mod: "Ctrl+", shift: "Shift+", alt: "Alt+" },
};

/** The platform of `userAgent`, whose keys the shortcuts are read and spelled for. */
export function spotlightPlatform(userAgent: string): SpotlightPlatform {
  return appleUserAgent.test(userAgent) ? "apple" : "other";
}

/** The source a leading prefix in `input` names, and what is left to search for. */
export function parseSpotlightInput(input: string, sources: readonly SpotlightSource[]) {
  const scope = sources.find(source => input.startsWith(source.prefix)) ?? null;
  const query = scope ? input.slice(scope.prefix.length) : input;

  return { scope, query: query.trim() };
}

/** Whether `event` is `shortcut`. */
export function matchesShortcut(
  shortcut: SpotlightShortcut,
  event: SpotlightKeyEvent,
  platform: SpotlightPlatform,
  layout: SpotlightKeyboardLayout | null,
): boolean {
  const mod = platform === "apple" ? event.metaKey : event.ctrlKey;
  const other = platform === "apple" ? event.ctrlKey : event.metaKey;

  const sameModifiers =
    mod === Boolean(shortcut.mod) &&
    !other &&
    event.shiftKey === Boolean(shortcut.shift) &&
    event.altKey === Boolean(shortcut.alt);

  const sameCharacter = event.key.toLowerCase() === shortcut.key;
  // On an Apple keyboard ⌥ turns a letter into another character (⌥A types `å`), so there the physical key stands in
  // for it, read through the layout. Without one, `code` names the key after its QWERTY letter.
  const physicalCharacter = layout ? layout.get(event.code) : event.code.replace(/^Key/, "").toLowerCase();
  const samePhysicalKey = platform === "apple" && event.altKey && physicalCharacter === shortcut.key;

  return sameModifiers && (sameCharacter || samePhysicalKey);
}

/**
 * Whether `shortcut` is also how the platform types a character: ⌥ and a letter, on an Apple keyboard. In a text field
 * such a shortcut leaves the key to the field, or `å` and `π` could not be typed anywhere in Hangar.
 */
export function shortcutTypesText(shortcut: SpotlightShortcut, platform: SpotlightPlatform): boolean {
  return platform === "apple" && Boolean(shortcut.alt) && !shortcut.mod;
}

/** Whether `target` takes typed text: a field, or a contenteditable such as the YAML editor. */
export function isTextField(target: EventTarget | null): boolean {
  return target instanceof Element && target.closest(textFields) !== null;
}

/** `shortcut` as the platform writes it: `⌘⇧K`, `Ctrl+Shift+K`. */
export function shortcutLabel(shortcut: SpotlightShortcut, platform: SpotlightPlatform): string {
  const symbols = modifierSymbols[platform];

  const modifiers = [
    shortcut.mod ? symbols.mod : "",
    shortcut.shift ? symbols.shift : "",
    shortcut.alt ? symbols.alt : "",
  ];

  return `${modifiers.join("")}${shortcut.key.toUpperCase()}`;
}

/**
 * The key a press or a click stands for: `mod` is ⌘ on Apple devices and Ctrl elsewhere, as for the shortcuts (on a
 * Mac, Ctrl+click is a right click). Shift counts only with it; any other combination is plain Enter.
 */
export function spotlightActionKey(event: SpotlightPickEvent, platform: SpotlightPlatform): SpotlightActionKey {
  const mod = platform === "apple" ? event.metaKey : event.ctrlKey;

  if (!mod) {
    return "enter";
  }

  return event.shiftKey ? "modShift" : "mod";
}

/** What `key` picks on `item`: its own action, or Enter's. */
export function spotlightAction(item: SpotlightItem, key: SpotlightActionKey): SpotlightAction {
  return item.actions[key] ?? item.actions.enter;
}
