import { cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { renderAt } from "#mock/page.tsx";

/** How many times the page asked for the palette's module. */
const requested = vi.hoisted(() => ({ count: 0 }));

// The palette's chunk unreachable, as behind a tunnel that dropped: each request of it fails.
vi.mock("#routes/_app/-shell/spotlight-palette.tsx", () => {
  requested.count += 1;

  throw new Error("Failed to fetch dynamically imported module");
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("a preload of the search palette that fails", () => {
  it("holds nothing: the button's hover and focus try again, then Ctrl+K, whose failure is logged", async () => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => undefined);

    // The browser never idle: the preloads are the button's.
    vi.stubGlobal("requestIdleCallback", () => 1);
    vi.stubGlobal("cancelIdleCallback", () => undefined);
    renderAt("/user/settings");
    await screen.findByRole("heading", { name: "User settings" });

    const button = screen.getByRole("button", { name: "Search everywhere" });

    expect(requested.count).toBe(0);
    fireEvent.pointerEnter(button);
    await waitFor(() => expect(requested.count).toBe(1));
    fireEvent.focus(button);
    await waitFor(() => expect(requested.count).toBe(2));

    fireEvent.keyDown(window, { key: "k", code: "KeyK", ctrlKey: true });

    await waitFor(() => expect(requested.count).toBe(3));
    await waitFor(() =>
      expect(logged).toHaveBeenCalledWith("The search palette could not be shown", expect.anything()),
    );

    expect(screen.queryByRole("dialog")).toBeNull();
  });
});
