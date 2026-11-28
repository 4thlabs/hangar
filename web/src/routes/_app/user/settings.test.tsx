import { cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { renderAt } from "#mock/page.tsx";

afterEach(() => {
  cleanup();
  document.cookie = "theme=; max-age=0; path=/";
  document.cookie = "theme_palette=; max-age=0; path=/";
});

describe("/user/settings", () => {
  it("shows the look picked, and applies and remembers another at once", async () => {
    document.cookie = "theme_palette=nord; path=/";
    renderAt("/user/settings");

    expect(await screen.findByRole("heading", { name: "User settings" })).toBeDefined();
    expect(screen.getByRole("button", { name: "Palette" }).textContent).toBe("Nord");
    expect(screen.getByRole("button", { name: "Mode" }).textContent).toBe("System");

    fireEvent.click(screen.getByRole("button", { name: "Mode" }));
    fireEvent.click(await screen.findByRole("menuitemradio", { name: "Dark" }));

    await waitFor(() => expect(screen.getByRole("button", { name: "Mode" }).textContent).toBe("Dark"));
    expect(document.cookie).toContain("theme=dark");
    expect(document.documentElement.classList.contains("dark")).toBe(true);
  });
});
