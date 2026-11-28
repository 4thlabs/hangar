import { cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  getJobsListMockHandler,
  getSelfUpdateStatusMockHandler,
  getSpotlightAppsMockHandler,
  getStoreStatusMockHandler,
} from "#libs/api/mock";
import { coded, countCalls, network } from "#mock/network.ts";
import { renderAt } from "#mock/page.tsx";

/** The installed apps as the server lists them: Vaultwarden, which the reverse proxy serves, and Jellyfin. */
function installedApps() {
  network.use(
    getSpotlightAppsMockHandler([
      { id: "jellyfin", name: "Jellyfin", icon: null, url: null },
      { id: "vaultwarden", name: "Vaultwarden", icon: "vw.svg", url: "https://bitwarden.example.com" },
    ]),
  );
}

/** Presses Ctrl and `key`, as the shortcuts are read off Apple devices, which the tests' browser is not. */
function press(key: string, modifiers: Partial<KeyboardEventInit> = {}) {
  fireEvent.keyDown(window, { key, code: `Key${key.toUpperCase()}`, ...modifiers });
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("the search palette", () => {
  it("opens on its shortcut, lists the apps and the pages, and goes to the page picked", async () => {
    const reads = countCalls();

    installedApps();
    network.use(
      getStoreStatusMockHandler({ url: "https://example.com/store.git", installed: true, sync: null }),
      getJobsListMockHandler([]),
      getSelfUpdateStatusMockHandler({ state: "ready", image: "ghcr.io/4thlabs/hangar:latest" }),
    );

    const router = renderAt("/user/settings");

    await screen.findByRole("heading", { name: "User settings" });
    expect(reads("GET /api/spotlight/apps")).toBe(0);

    press("k", { ctrlKey: true });

    const palette = await screen.findByRole("dialog");

    expect(await within(palette).findByText("Vaultwarden")).toBeDefined();
    expect(within(palette).getByText("Jellyfin")).toBeDefined();
    expect(within(palette).getByText("Settings › Hangar")).toBeDefined();

    fireEvent.click(within(palette).getByText("Settings › Hangar"));

    await waitFor(() => expect(router.state.location.pathname).toBe("/settings"));
    expect(router.state.location.hash).toBe("hangar");
    expect(await screen.findByDisplayValue("ghcr.io/4thlabs/hangar:latest")).toBeDefined();
  });

  it("narrows to the apps on their shortcut, and opens an app the reverse proxy serves in a new tab", async () => {
    const open = vi.spyOn(window, "open").mockReturnValue(null);

    installedApps();
    renderAt("/user/settings");
    await screen.findByRole("heading", { name: "User settings" });

    press("a", { altKey: true });

    const palette = await screen.findByRole("dialog");

    expect(await within(palette).findByText("Vaultwarden")).toBeDefined();
    expect(within(palette).queryByText("Settings › Hangar")).toBeNull();
    expect(within(palette).getByPlaceholderText("Search in Apps…")).toBeDefined();

    fireEvent.click(within(palette).getByText("Vaultwarden"));

    expect(open).toHaveBeenCalledWith("https://bitwarden.example.com", "_blank", "noopener");
  });

  it("says the apps could not be read, and still lists the pages", async () => {
    network.use(
      getSpotlightAppsMockHandler(() => {
        // A hangar.yml that does not parse, which the server refuses with a 400, read only once.
        throw coded(400, {
          code: "config.invalid",
          params: { field: "categories", reason: "missing field `categories`" },
          message: "invalid hangar.yml: categories: missing field `categories`",
        });
      }),
    );

    renderAt("/user/settings");
    await screen.findByRole("heading", { name: "User settings" });

    fireEvent.click(screen.getByRole("button", { name: "Search everywhere" }));

    const palette = await screen.findByRole("dialog");

    expect(await within(palette).findByText("Apps: could not load.")).toBeDefined();
    expect(within(palette).getByText("Settings › Store")).toBeDefined();
  });
});
