import { cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { getStoreAppsMockHandler } from "#libs/api/mock";
import { countCalls, network } from "#mock/network.ts";
import { renderAt } from "#mock/page.tsx";

/** How many times the page asked for the palette's module. */
const requested = vi.hoisted(() => ({ count: 0 }));

vi.mock("#routes/_app/-shell/spotlight-palette.tsx", async importOriginal => {
  requested.count += 1;

  return importOriginal();
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("the search palette's preload", () => {
  it("loads the palette once the shell has rendered and the browser is idle, without opening it or reading the apps", async () => {
    const reads = countCalls();
    const idle: (() => void)[] = [];

    vi.stubGlobal("requestIdleCallback", (callback: () => void) => idle.push(callback));
    vi.stubGlobal("cancelIdleCallback", () => undefined);
    renderAt("/user/settings");
    await screen.findByRole("heading", { name: "User settings" });

    expect(requested.count).toBe(0);
    idle.forEach(callback => callback());
    await waitFor(() => expect(requested.count).toBe(1));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(reads("GET /api/store/apps")).toBe(0);

    // Opened, it loads nothing more: only the apps are read.
    network.use(getStoreAppsMockHandler({ apps: [], counts: { installed: 0, available: 0 } }));
    fireEvent.keyDown(window, { key: "k", code: "KeyK", ctrlKey: true });

    expect(await within(await screen.findByRole("dialog")).findByText("Settings › Hangar")).toBeDefined();
    expect(requested.count).toBe(1);
    await waitFor(() => expect(reads("GET /api/store/apps")).toBe(1));
  });
});
