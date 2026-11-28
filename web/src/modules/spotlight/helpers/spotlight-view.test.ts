import { describe, expect, it } from "vitest";
import type { SpotlightItem, SpotlightSource } from "#modules/common/helpers/spotlight-items.ts";
import { filterSpotlightItems, spotlightView } from "#modules/spotlight/helpers/spotlight-view.ts";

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

describe("filterSpotlightItems", () => {
  const items = [item("Jellyfin"), item("Vaultwarden", ["bitwarden"]), item("Immich")];

  it("keeps every item, in order, for an empty query", () => {
    expect(filterSpotlightItems("", items).map(result => result.label)).toEqual(["Jellyfin", "Vaultwarden", "Immich"]);
  });

  it("matches on keywords as well as on the label", () => {
    expect(filterSpotlightItems("bitw", items).map(result => result.label)).toEqual(["Vaultwarden"]);
  });
});

describe("spotlightView", () => {
  const apps = source("apps", "@");
  const pages = source("pages", "/");

  it("groups the matches by source, in the sources' order, and leaves out a source with none", () => {
    const view = spotlightView(
      [
        { source: apps, results: { status: "ready", items: [item("Jellyfin"), item("Immich")], readFailed: false } },
        { source: pages, results: { status: "ready", items: [item("Settings")], readFailed: false } },
      ],
      null,
      "jelly",
    );

    expect(view.groups.map(group => [group.source.id, group.items.map(found => found.label)])).toEqual([
      ["apps", ["Jellyfin"]],
    ]);

    expect(view).toMatchObject({ scope: null, failed: [], isLoading: false });
  });

  it("narrows to its scope, and tells a source that has nothing yet or failed", () => {
    const all = [
      { source: apps, results: { status: "failed" } },
      { source: pages, results: { status: "pending" } },
    ] as const;

    expect(spotlightView(all, null, "")).toMatchObject({ groups: [], failed: [apps], isLoading: true });
    expect(spotlightView(all, "apps", "")).toMatchObject({ scope: apps, failed: [apps], isLoading: false });
  });

  it("keeps the items of a source whose read again failed, and tells it failed", () => {
    const view = spotlightView(
      [{ source: apps, results: { status: "ready", items: [item("Jellyfin")], readFailed: true } }],
      null,
      "",
    );

    expect(view.groups.map(group => group.items.map(found => found.label))).toEqual([["Jellyfin"]]);
    expect(view.failed).toEqual([apps]);
  });
});
