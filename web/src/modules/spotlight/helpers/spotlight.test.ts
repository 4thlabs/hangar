import { describe, expect, it } from "vitest";
import type { SpotlightItem, SpotlightSource } from "#modules/common/helpers/spotlight-items.ts";
import {
  matchesShortcut,
  parseSpotlightInput,
  shortcutLabel,
  shortcutTypesText,
  spotlightAction,
  spotlightActionKey,
  spotlightPlatform,
  spotlightShortcut,
} from "#modules/spotlight/helpers/spotlight.ts";

const source = (id: string, prefix: string): SpotlightSource => ({
  id,
  label: () => id,
  prefix,
  shortcut: { key: id[0]!, alt: true },
});

const item = (label: string, keywords?: string[]): SpotlightItem => ({
  id: label,
  label,
  ...(keywords && { keywords }),
  actions: { enter: { kind: "navigate", label: "View", href: `/apps/${label}` } },
});

const keyEvent = (key: string, modifiers: Partial<KeyboardEvent> = {}) => ({
  key,
  code: `Key${key.toUpperCase()}`,
  metaKey: false,
  ctrlKey: false,
  shiftKey: false,
  altKey: false,
  ...modifiers,
});

describe("spotlightPlatform", () => {
  it("tells Apple devices from the others by their user agent", () => {
    expect(spotlightPlatform("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0)")).toBe("apple");
    expect(spotlightPlatform("Mozilla/5.0 (iPhone; CPU iPhone OS 17_0)")).toBe("apple");
    expect(spotlightPlatform("Mozilla/5.0 (X11; Linux x86_64)")).toBe("other");
  });
});

describe("parseSpotlightInput", () => {
  const sources = [source("apps", "@"), source("pages", "/")];

  it("narrows to the source whose prefix starts the input, and drops the prefix", () => {
    const { scope, query } = parseSpotlightInput("@ jelly", sources);

    expect(scope?.id).toBe("apps");
    expect(query).toBe("jelly");
  });

  it("searches every source when no prefix leads", () => {
    expect(parseSpotlightInput("jelly@", sources)).toEqual({ scope: null, query: "jelly@" });
  });
});

describe("matchesShortcut", () => {
  it("reads mod as ⌘ on Apple devices and as Ctrl elsewhere", () => {
    expect(matchesShortcut(spotlightShortcut, keyEvent("k", { metaKey: true }), "apple", null)).toBe(true);
    expect(matchesShortcut(spotlightShortcut, keyEvent("k", { ctrlKey: true }), "apple", null)).toBe(false);
    expect(matchesShortcut(spotlightShortcut, keyEvent("k", { ctrlKey: true }), "other", null)).toBe(true);
  });

  it("refuses an extra modifier", () => {
    expect(matchesShortcut(spotlightShortcut, keyEvent("k", { ctrlKey: true, shiftKey: true }), "other", null)).toBe(
      false,
    );
  });

  it("accepts the physical key when ⌥ changed the character on an Apple keyboard", () => {
    const optionA = { ...keyEvent("å", { altKey: true }), code: "KeyA" };

    expect(matchesShortcut({ key: "a", alt: true }, optionA, "apple", null)).toBe(true);
  });

  it("reads the physical key through the layout: on an AZERTY Mac, ⌥ and the A key is ⌥A", () => {
    const azerty = new Map([
      ["KeyQ", "a"],
      ["KeyA", "q"],
    ]);

    const optionA = { ...keyEvent("æ", { altKey: true }), code: "KeyQ" };
    const optionQ = { ...keyEvent("‡", { altKey: true }), code: "KeyA" };

    expect(matchesShortcut({ key: "a", alt: true }, optionA, "apple", azerty)).toBe(true);
    expect(matchesShortcut({ key: "a", alt: true }, optionQ, "apple", azerty)).toBe(false);
  });

  it("reads the character, not the physical key, elsewhere: Alt+Q on AZERTY is not Alt+A", () => {
    const azertyAltQ = { ...keyEvent("q", { altKey: true }), code: "KeyA" };
    const azertyAltA = { ...keyEvent("a", { altKey: true }), code: "KeyQ" };

    expect(matchesShortcut({ key: "a", alt: true }, azertyAltQ, "other", null)).toBe(false);
    expect(matchesShortcut({ key: "a", alt: true }, azertyAltA, "other", null)).toBe(true);
  });
});

describe("shortcutTypesText", () => {
  it("flags ⌥ and a letter on an Apple keyboard, which types a character", () => {
    expect(shortcutTypesText({ key: "a", alt: true }, "apple")).toBe(true);
    expect(shortcutTypesText({ key: "a", alt: true }, "other")).toBe(false);
    expect(shortcutTypesText(spotlightShortcut, "apple")).toBe(false);
  });
});

describe("shortcutLabel", () => {
  it("spells a shortcut the way the platform does", () => {
    expect(shortcutLabel({ key: "a", mod: true, shift: true }, "apple")).toBe("⌘⇧A");
    expect(shortcutLabel({ key: "a", mod: true, shift: true }, "other")).toBe("Ctrl+Shift+A");
  });
});

describe("spotlightActionKey", () => {
  it("reads ⌘ as mod on Apple devices, with Shift as modShift, and Shift alone as plain Enter", () => {
    expect(spotlightActionKey(keyEvent("Enter"), "apple")).toBe("enter");
    expect(spotlightActionKey(keyEvent("Enter", { shiftKey: true }), "apple")).toBe("enter");
    expect(spotlightActionKey(keyEvent("Enter", { metaKey: true }), "apple")).toBe("mod");
    expect(spotlightActionKey(keyEvent("Enter", { metaKey: true, shiftKey: true }), "apple")).toBe("modShift");
  });

  it("leaves Ctrl alone on Apple devices, and reads it as mod elsewhere", () => {
    expect(spotlightActionKey(keyEvent("Enter", { ctrlKey: true, shiftKey: true }), "apple")).toBe("enter");
    expect(spotlightActionKey(keyEvent("Enter", { ctrlKey: true, shiftKey: true }), "other")).toBe("modShift");
    expect(spotlightActionKey(keyEvent("Enter", { metaKey: true }), "other")).toBe("enter");
  });
});

describe("spotlightAction", () => {
  const page = { kind: "navigate", label: "View the page", href: "/apps/jellyfin" } as const;
  const open = { kind: "open", label: "Open", url: "https://jellyfin.example.com" } as const;
  const edit = { kind: "navigate", label: "Edit", href: "/store/jellyfin/edit" } as const;

  it("picks the action of the key", () => {
    const routed: SpotlightItem = { id: "a", label: "A", actions: { enter: page, mod: edit, modShift: open } };

    expect(spotlightAction(routed, "enter")).toBe(page);
    expect(spotlightAction(routed, "mod")).toBe(edit);
    expect(spotlightAction(routed, "modShift")).toBe(open);
  });

  it("falls back to Enter's action for a key the item leaves out", () => {
    const unrouted: SpotlightItem = { id: "b", label: "B", actions: { enter: page, mod: edit } };

    expect(spotlightAction(unrouted, "modShift")).toBe(page);
    expect(spotlightAction(item("Pages"), "modShift")).toEqual(item("Pages").actions.enter);
  });
});
