import { describe, expect, it } from "vitest";
import { appsSpotlightItems } from "#modules/apps/helpers/apps-spotlight.ts";

describe("appsSpotlightItems", () => {
  it("opens an app the reverse proxy serves first, then offers its page and its editor", () => {
    const [vaultwarden] = appsSpotlightItems([
      { id: "vaultwarden", name: "Vaultwarden", icon: "vw.svg", url: "https://bitwarden.example.com" },
    ]);

    expect(vaultwarden).toEqual({
      id: "vaultwarden",
      label: "Vaultwarden",
      keywords: ["vaultwarden"],
      icon: { kind: "image", url: "vw.svg" },
      actions: {
        enter: { kind: "open", label: "Open", url: "https://bitwarden.example.com" },
        mod: { kind: "navigate", label: "View the page", href: "/apps/vaultwarden" },
        modShift: { kind: "navigate", label: "Edit", href: "/store/vaultwarden/edit" },
      },
    });
  });

  it("goes to the page of an app the reverse proxy does not serve, and still offers its editor", () => {
    const [jellyfin] = appsSpotlightItems([{ id: "jellyfin", name: "Jellyfin", icon: null, url: null }]);

    expect(jellyfin?.icon).toBeUndefined();
    expect(jellyfin?.actions).toEqual({
      enter: { kind: "navigate", label: "View the page", href: "/apps/jellyfin" },
      modShift: { kind: "navigate", label: "Edit", href: "/store/jellyfin/edit" },
    });
  });
});
