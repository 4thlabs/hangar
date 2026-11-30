import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { StoreApps } from "#libs/api";
import { getStoreAppsMockHandler } from "#libs/api/mock";
import { countCalls, network, problem } from "#mock/network.ts";
import { renderAt } from "#mock/page.tsx";

/** How many times the page asked for the palette's module. */
const requested = vi.hoisted(() => ({ count: 0 }));

vi.mock("#routes/_app/-shell/spotlight-palette.tsx", async importOriginal => {
  requested.count += 1;

  return importOriginal();
});

/** The store's apps: Jellyfin, installed. */
const storeApps: StoreApps = {
  apps: [{ id: "jellyfin", name: "Jellyfin", icon: null, installed: true, swarmReady: false, url: null }],
  counts: { installed: 1, available: 0 },
};

/** Once the tasks queued so far ran: a fetch started meanwhile has reached the network by then. */
function nextTask(): Promise<void> {
  return new Promise(resolve => setTimeout(resolve, 0));
}

/** The user settings page, its shell's preloads run by `idle`'s callbacks alone. */
async function renderWithIdle(idle: (() => void)[] = []) {
  vi.stubGlobal("requestIdleCallback", (callback: () => void) => idle.push(callback));
  vi.stubGlobal("cancelIdleCallback", () => undefined);
  renderAt("/user/settings");
  await screen.findByRole("heading", { name: "User settings" });
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe("the search palette's preload", () => {
  it("loads and mounts the palette once the shell has rendered and the browser is idle, and reads its apps, without opening it", async () => {
    vi.useFakeTimers({ toFake: ["Date"], shouldAdvanceTime: true });

    const reads = countCalls();
    const idle: (() => void)[] = [];

    network.use(getStoreAppsMockHandler(storeApps));
    await renderWithIdle(idle);

    expect(requested.count).toBe(0);
    expect(reads("GET /api/store/apps")).toBe(0);
    idle.forEach(callback => callback());
    await waitFor(() => expect(requested.count).toBe(1));
    // Its module loaded, the palette is mounted, closed, and its apps are read.
    await act(async () => {
      await import("#routes/_app/-shell/spotlight-palette.tsx");
      await nextTask();
    });

    expect(screen.queryByRole("dialog")).toBeNull();
    await waitFor(() => expect(reads("GET /api/store/apps")).toBe(1));

    // Opened, it shows in the render of the shortcut, its apps with it: no lazy component suspends, whose fallback
    // React would hold for 300 ms, and no read is awaited. It loads nothing more, and reads the apps again, once past
    // the client's `staleTime`: a read of less than 15 seconds is taken as it is.
    vi.setSystemTime(Date.now() + 15_000);
    fireEvent.keyDown(window, { key: "k", code: "KeyK", ctrlKey: true });

    const palette = within(screen.getByRole("dialog"));

    expect(palette.getByText("Jellyfin")).toBeDefined();
    expect(palette.getByText("Settings › Hangar")).toBeDefined();
    expect(requested.count).toBe(1);
    await waitFor(() => expect(reads("GET /api/store/apps")).toBe(2));
  });

  it("reads the apps as the pointer or the focus reaches the button, once while they are cached", async () => {
    const reads = countCalls();

    network.use(getStoreAppsMockHandler(storeApps));
    // The browser never idle: the preloads are the button's.
    await renderWithIdle();

    const button = screen.getByRole("button", { name: "Search everywhere" });

    fireEvent.pointerEnter(button);
    await waitFor(() => expect(reads("GET /api/store/apps")).toBe(1));
    fireEvent.focus(button);
    await act(nextTask);

    expect(reads("GET /api/store/apps")).toBe(1);
  });

  it("says nothing of a read that fails: the opening reads the apps again and shows its own", async () => {
    const reads = countCalls();
    const idle: (() => void)[] = [];
    let failed = false;

    network.use(
      getStoreAppsMockHandler(() => {
        if (!failed) {
          failed = true;

          throw problem(404, "the store is not installed");
        }

        return storeApps;
      }),
    );

    await renderWithIdle(idle);
    idle.forEach(callback => callback());
    await waitFor(() => expect(reads("GET /api/store/apps")).toBe(1));
    await act(nextTask);

    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByText("the store is not installed")).toBeNull();

    fireEvent.keyDown(window, { key: "k", code: "KeyK", ctrlKey: true });

    expect(await within(await screen.findByRole("dialog")).findByText("Jellyfin")).toBeDefined();
    expect(reads("GET /api/store/apps")).toBe(2);
  });
});
