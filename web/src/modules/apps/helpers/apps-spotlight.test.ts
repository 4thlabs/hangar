import { describe, expect, it } from "vitest";
import type { StoreApp } from "#libs/api";
import { appsSpotlightItems, appsSpotlightResults } from "#modules/apps/helpers/apps-spotlight.ts";

/** An installed app of the store, which the reverse proxy serves at `url`, or not. */
function app(id: string, name: string, url: string | null = null, icon: string | null = null): StoreApp {
  return { id, name, icon, installed: true, swarmReady: false, url };
}

describe("appsSpotlightItems", () => {
  it("goes to the page of an app the reverse proxy serves, then offers its editor, then opens it", () => {
    const [vaultwarden] = appsSpotlightItems([
      app("vaultwarden", "Vaultwarden", "https://bitwarden.example.com", "vw.svg"),
    ]);

    expect(vaultwarden).toEqual({
      id: "vaultwarden",
      label: "Vaultwarden",
      keywords: ["vaultwarden"],
      icon: { kind: "image", url: "vw.svg" },
      actions: {
        enter: { kind: "navigate", label: "View the page", href: "/apps/vaultwarden" },
        mod: { kind: "navigate", label: "Edit", href: "/store/vaultwarden/edit" },
        modShift: { kind: "open", label: "Open", url: "https://bitwarden.example.com" },
      },
    });
  });

  it("goes to the page of an app the reverse proxy does not serve, then offers its editor, with nothing to open", () => {
    const [jellyfin] = appsSpotlightItems([app("jellyfin", "Jellyfin")]);

    expect(jellyfin?.icon).toBeUndefined();
    expect(jellyfin?.actions).toEqual({
      enter: { kind: "navigate", label: "View the page", href: "/apps/jellyfin" },
      mod: { kind: "navigate", label: "Edit", href: "/store/jellyfin/edit" },
    });
  });

  it("lists the installed apps alone, by name whatever its case, then by id", () => {
    const items = appsSpotlightItems([
      { ...app("immich", "Immich"), installed: false },
      app("jellyfin", "Jellyfin"),
      app("pihole", "adguard home"),
      app("plex", "jellyfin"),
      app("vaultwarden", "Vaultwarden"),
    ]);

    expect(items.map(item => item.id)).toEqual(["pihole", "jellyfin", "plex", "vaultwarden"]);
  });
});

describe("appsSpotlightResults", () => {
  const apps = [app("jellyfin", "Jellyfin")];

  it("waits for the first read, and says it failed when it did", () => {
    expect(appsSpotlightResults({ apps: undefined, isError: false, isFetching: true }).results).toEqual({
      status: "pending",
    });

    expect(appsSpotlightResults({ apps: undefined, isError: true, isFetching: false }).results).toEqual({
      status: "failed",
    });
  });

  it("keeps the apps a read again could not refresh, and says it failed but while it reads again", () => {
    const failed = appsSpotlightResults({ apps, isError: true, isFetching: false }).results;
    const readAgain = appsSpotlightResults({ apps, isError: true, isFetching: true }).results;

    expect(failed).toMatchObject({ status: "ready", readFailed: true });
    expect(readAgain).toMatchObject({ status: "ready", readFailed: false });
  });
});
