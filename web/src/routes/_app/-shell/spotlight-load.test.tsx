import { cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { renderAt } from "#mock/page.tsx";

// The palette's chunk gone, as when a tab stayed open across an update of Hangar: its import fails.
vi.mock("#routes/_app/-shell/spotlight-palette.tsx", () => {
  throw new Error("Failed to fetch dynamically imported module");
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("a search palette that cannot load", () => {
  it("takes nothing else down: the page stays, and the failure is logged", async () => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => undefined);

    renderAt("/user/settings");
    await screen.findByRole("heading", { name: "User settings" });

    fireEvent.keyDown(window, { key: "k", code: "KeyK", ctrlKey: true });

    await waitFor(() =>
      expect(logged).toHaveBeenCalledWith("The search palette could not be shown", expect.anything()),
    );

    expect(screen.getByRole("heading", { name: "User settings" })).toBeDefined();
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});
