import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { StoreApp, StoreApps } from "#libs/api";
import {
  getConfigReadMockHandler,
  getDockerProjectsMockHandler,
  getEnvReadMockHandler,
  getJobsListMockHandler,
  getSelfUpdateStatusMockHandler,
  getStoreAppsMockHandler,
  getStoreStatusMockHandler,
} from "#libs/api/mock";
import { coded, countCalls, network, problem } from "#mock/network.ts";
import { renderAt } from "#mock/page.tsx";

/** An app of the store, which the reverse proxy serves at `url`, or not. */
function app(id: string, name: string, installed: boolean, url: string | null = null): StoreApp {
  return { id, name, icon: url ? `${id}.svg` : null, installed, swarmReady: false, url };
}

/** The store's apps of `apps`, by id as the server lists them, with their counts. */
function listing(apps: StoreApp[]): StoreApps {
  const installed = apps.filter(candidate => candidate.installed).length;

  return { apps, counts: { installed, available: apps.length - installed } };
}

/**
 * The store's apps: Vaultwarden, which the reverse proxy serves, and Jellyfin, installed; Immich, not installed, which
 * the palette leaves out.
 */
const storeApps = listing([
  app("immich", "Immich", false),
  app("jellyfin", "Jellyfin", true),
  app("vaultwarden", "Vaultwarden", true, "https://bitwarden.example.com"),
]);

/** The store's apps as the server lists them. */
function installedApps() {
  network.use(getStoreAppsMockHandler(storeApps));
}

/**
 * Presses `key` with `modifiers` on `target`, the window unless said: Ctrl is the shortcuts' mod off Apple devices, which
 * the tests' browser is, unless a test gives it a Mac's user agent. False when a handler took the key, as a shortcut
 * does by preventing its default.
 */
function press(key: string, modifiers: Partial<KeyboardEventInit> = {}, target: Window | Element = window): boolean {
  return fireEvent.keyDown(target, { key, code: `Key${key.toUpperCase()}`, ...modifiers });
}

/** Once the tasks queued so far ran: a fetch started meanwhile has reached the network by then. */
function nextTask(): Promise<void> {
  return new Promise(resolve => setTimeout(resolve, 0));
}

/** A hangar.yml that does not parse, which the server refuses with a 400, read once: a 400 is not tried again. */
function invalidConfig(): Response {
  return coded(400, {
    code: "config.invalid",
    params: { field: "categories", reason: "missing field `categories`" },
    message: "invalid hangar.yml: categories: missing field `categories`",
  });
}

/** Opens `/user/settings`, a page that reads nothing, once it shows. */
async function userSettings() {
  const router = renderAt("/user/settings");

  await screen.findByRole("heading", { name: "User settings" });

  return router;
}

/** The palette's field. */
function field(palette: HTMLElement): HTMLInputElement {
  return within(palette).getByRole<HTMLInputElement>("combobox", { name: "Search" });
}

// The palette loads once the browser is idle, or at its first opening: its module is transformed once here, before any
// test waits for it, as a run of every file at once can take longer than a test's wait to transform it.
beforeAll(async () => {
  await import("#routes/_app/-shell/spotlight-palette.tsx");
});

// The browser never idle: the reads counted here are the openings', and the preloads have tests of their own.
beforeEach(() => {
  vi.stubGlobal("requestIdleCallback", () => 1);
  vi.stubGlobal("cancelIdleCallback", () => undefined);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe("the search palette", () => {
  it("opens on its shortcut, lists the apps and the pages, and goes to the page picked", async () => {
    const reads = countCalls();

    installedApps();
    network.use(
      getStoreStatusMockHandler({ url: "https://example.com/store.git", installed: true, sync: null }),
      getEnvReadMockHandler({ variables: {} }),
      getConfigReadMockHandler({ source: "" }),
      getJobsListMockHandler([]),
      getSelfUpdateStatusMockHandler({ state: "ready", image: "ghcr.io/4thlabs/hangar:latest", run: null }),
    );

    const router = renderAt("/user/settings");

    await screen.findByRole("heading", { name: "User settings" });
    expect(reads("GET /api/store/apps")).toBe(0);

    press("k", { ctrlKey: true });

    const palette = await screen.findByRole("dialog");

    expect(await within(palette).findByText("Vaultwarden")).toBeDefined();
    expect(within(palette).getByText("Jellyfin")).toBeDefined();
    expect(within(palette).queryByText("Immich")).toBeNull();
    expect(within(palette).getByText("Settings › Hangar")).toBeDefined();

    fireEvent.click(within(palette).getByText("Settings › Hangar"));

    await waitFor(() => expect(router.state.location.pathname).toBe("/settings"));
    expect(router.state.location.hash).toBe("hangar");
    expect(await screen.findByDisplayValue("ghcr.io/4thlabs/hangar:latest")).toBeDefined();
  });

  it("narrows to the apps on their shortcut, and opens an app the reverse proxy serves in a new tab on Ctrl+Shift+click", async () => {
    const open = vi.spyOn(window, "open").mockReturnValue(null);

    installedApps();
    renderAt("/user/settings");
    await screen.findByRole("heading", { name: "User settings" });

    press("a", { altKey: true });

    const palette = await screen.findByRole("dialog");

    expect(await within(palette).findByText("Vaultwarden")).toBeDefined();
    expect(within(palette).queryByText("Settings › Hangar")).toBeNull();
    expect(within(palette).getByPlaceholderText("Search in Apps…")).toBeDefined();

    fireEvent.click(within(palette).getByText("Vaultwarden"), { ctrlKey: true, shiftKey: true });

    expect(open).toHaveBeenCalledWith("https://bitwarden.example.com", "_blank", "noopener");
  });

  it("says the apps could not be read, and still lists the pages", async () => {
    network.use(
      getStoreAppsMockHandler(() => {
        throw invalidConfig();
      }),
    );

    renderAt("/user/settings");
    await screen.findByRole("heading", { name: "User settings" });

    fireEvent.click(screen.getByRole("button", { name: "Search everywhere" }));

    const palette = await screen.findByRole("dialog");

    expect(await within(palette).findByText("Apps: could not load.")).toBeDefined();
    expect(within(palette).getByText("Settings › Store")).toBeDefined();
  });

  it("reads the apps again at each opening, and not once it is closed", async () => {
    vi.useFakeTimers({ toFake: ["Date"], shouldAdvanceTime: true });

    const reads = countCalls();

    installedApps();
    await userSettings();

    press("k", { ctrlKey: true });
    expect(await within(await screen.findByRole("dialog")).findByText("Vaultwarden")).toBeDefined();
    expect(reads("GET /api/store/apps")).toBe(1);

    press("Escape", {}, field(screen.getByRole("dialog")));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    // A tab shown again reads the queries that are on: TanStack Query's focus manager listens to `visibilitychange` on
    // the window. The apps' is off while the palette is closed.
    await act(() => window.dispatchEvent(new Event("visibilitychange")));
    await nextTask();
    expect(reads("GET /api/store/apps")).toBe(1);

    // Past the client's `staleTime`: a read of less than 15 seconds is taken as it is.
    vi.setSystemTime(Date.now() + 15_000);
    press("k", { ctrlKey: true });
    expect(await within(await screen.findByRole("dialog")).findByText("Vaultwarden")).toBeDefined();
    await waitFor(() => expect(reads("GET /api/store/apps")).toBe(2));
  });

  it("shows at once the apps the store page read, and reads them again", async () => {
    vi.useFakeTimers({ toFake: ["Date"], shouldAdvanceTime: true });

    const reads = countCalls();
    let answer = () => {};

    installedApps();
    renderAt("/store");
    expect(await screen.findByText("Immich")).toBeDefined();
    expect(reads("GET /api/store/apps")).toBe(1);

    // The palette's read, which waits: what the store page read shows meanwhile.
    network.use(
      getStoreAppsMockHandler(async () => {
        await new Promise<void>(resolve => {
          answer = resolve;
        });

        return listing([app("jellyfin", "Jellyfin", true)]);
      }),
    );

    // Past the client's `staleTime`: a read of less than 15 seconds is taken as it is.
    vi.setSystemTime(Date.now() + 15_000);
    press("k", { ctrlKey: true });

    const palette = await screen.findByRole("dialog");

    expect(await within(palette).findByText("Vaultwarden")).toBeDefined();
    await waitFor(() => expect(reads("GET /api/store/apps")).toBe(2));
    expect(within(palette).getByText("Vaultwarden")).toBeDefined();

    answer();
    await waitFor(() => expect(within(palette).queryByText("Vaultwarden")).toBeNull());
    expect(within(palette).getByText("Jellyfin")).toBeDefined();
  });

  it("lists the apps with Docker down, as it reads nothing of Docker", async () => {
    const reads = countCalls();

    installedApps();
    network.use(
      getDockerProjectsMockHandler(() => {
        throw problem(503, "the Docker daemon could not be read");
      }),
    );

    await userSettings();

    press("k", { ctrlKey: true });

    const palette = await screen.findByRole("dialog");

    expect(await within(palette).findByText("Vaultwarden")).toBeDefined();
    expect(within(palette).getByText("Jellyfin")).toBeDefined();
    expect(reads("GET /api/docker/apps")).toBe(0);
  });

  it("keeps the apps a read again could not refresh, says it failed beside them, and not while it reads again", async () => {
    vi.useFakeTimers({ toFake: ["Date"], shouldAdvanceTime: true });

    let failing = false;
    let answered = Promise.resolve();

    network.use(
      getStoreAppsMockHandler(async () => {
        await answered;

        if (failing) {
          throw invalidConfig();
        }

        return listing([app("jellyfin", "Jellyfin", true)]);
      }),
    );

    await userSettings();

    press("k", { ctrlKey: true });
    expect(await within(await screen.findByRole("dialog")).findByText("Jellyfin")).toBeDefined();
    press("Escape", {}, field(screen.getByRole("dialog")));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

    failing = true;
    // Past the client's `staleTime`: a read of less than 15 seconds is taken as it is.
    vi.setSystemTime(Date.now() + 15_000);
    press("k", { ctrlKey: true });

    const palette = await screen.findByRole("dialog");

    expect(await within(palette).findByText("Apps: could not load.")).toBeDefined();
    expect(within(palette).getByText("Jellyfin")).toBeDefined();

    press("Escape", {}, field(palette));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

    // Opened again, while the read runs: what failed is not said again, as the read under way may succeed.
    const reads = countCalls();
    let answer = () => {};

    failing = false;
    answered = new Promise(resolve => {
      answer = resolve;
    });

    // Past the client's `staleTime`: a read of less than 15 seconds is taken as it is.
    vi.setSystemTime(Date.now() + 15_000);
    press("k", { ctrlKey: true });

    const reopened = await screen.findByRole("dialog");

    await waitFor(() => expect(reads("GET /api/store/apps")).toBe(1));
    expect(within(reopened).getByText("Jellyfin")).toBeDefined();
    expect(within(reopened).queryByText("Apps: could not load.")).toBeNull();

    answer();
    await nextTask();
    expect(within(reopened).queryByText("Apps: could not load.")).toBeNull();
  });

  it("narrows to the source a prefix names, and leaves it on Backspace in an empty field", async () => {
    installedApps();
    await userSettings();
    press("k", { ctrlKey: true });

    const palette = await screen.findByRole("dialog");

    await within(palette).findByText("Vaultwarden");
    fireEvent.change(field(palette), { target: { value: "@" } });

    expect(await within(palette).findByPlaceholderText("Search in Apps…")).toBeDefined();
    expect(field(palette).value).toBe("");
    expect(within(palette).queryByText("Settings › Hangar")).toBeNull();
    expect(within(palette).getByText("Vaultwarden")).toBeDefined();

    press("Backspace", {}, field(palette));

    expect(await within(palette).findByPlaceholderText("Search for an app, a page…")).toBeDefined();
    fireEvent.change(field(palette), { target: { value: "/hang" } });

    expect(await within(palette).findByPlaceholderText("Search in Pages…")).toBeDefined();
    expect(field(palette).value).toBe("hang");
    expect(within(palette).getByText("Settings › Hangar")).toBeDefined();
    expect(within(palette).queryByText("Vaultwarden")).toBeNull();
  });

  it("reads no app when it opens on the pages alone", async () => {
    const reads = countCalls();

    await userSettings();
    press("p", { altKey: true });

    const palette = await screen.findByRole("dialog");

    expect(await within(palette).findByText("Settings › Hangar")).toBeDefined();
    expect(within(palette).getByPlaceholderText("Search in Pages…")).toBeDefined();
    expect(reads("GET /api/store/apps")).toBe(0);
  });

  it("goes to an app's page on Enter, to its editor on Ctrl+Enter, and opens it on Ctrl+Shift+Enter", async () => {
    installedApps();

    const router = await userSettings();
    const navigate = vi.spyOn(router, "navigate").mockResolvedValue(undefined);
    const open = vi.spyOn(window, "open").mockReturnValue(null);

    /** Opens the palette on Vaultwarden alone, then presses Enter with `modifiers`, once it is highlighted. */
    async function pick(modifiers: Partial<KeyboardEventInit>) {
      press("k", { ctrlKey: true });

      const palette = await screen.findByRole("dialog");

      fireEvent.change(field(palette), { target: { value: "vault" } });
      await waitFor(() => expect(within(palette).queryByText("Jellyfin")).toBeNull());
      await within(palette).findByText("Open");
      press("Enter", modifiers, field(palette));
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    }

    for (const [modifiers, href] of [
      [{}, "/apps/vaultwarden"],
      [{ ctrlKey: true }, "/store/vaultwarden/edit"],
    ] as const) {
      await pick(modifiers);

      expect(navigate).toHaveBeenLastCalledWith(expect.objectContaining({ href }));
    }

    await pick({ ctrlKey: true, shiftKey: true });

    expect(open).toHaveBeenCalledWith("https://bitwarden.example.com", "_blank", "noopener");
    expect(navigate).toHaveBeenCalledTimes(2);
  });

  it("leaves ⌥ and a letter to a text field on a Mac, where they type a character", async () => {
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0)");
    installedApps();
    await userSettings();

    const text = document.createElement("input");

    document.body.append(text);

    // Not taken: the field types `å`. The shortcut prevents the key's default when it opens the palette.
    expect(press("å", { altKey: true, code: "KeyA" }, text)).toBe(true);
    expect(press("å", { altKey: true, code: "KeyA" })).toBe(false);
    expect(await within(await screen.findByRole("dialog")).findByPlaceholderText("Search in Apps…")).toBeDefined();
    text.remove();
  });
});
