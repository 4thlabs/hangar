import { cleanup, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { renderAt } from "#mock/page.tsx";

// The appearance card throws as it renders: what its region is for.
vi.mock("#modules/settings/components/appearance-settings-card.tsx", () => ({
  AppearanceSettingsCard: () => {
    throw new Error("the card could not render");
  },
}));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("/user/settings with a card that throws", () => {
  it("fails in the card's region, with a Retry, and keeps the page", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    renderAt("/user/settings");

    expect(await screen.findByText("Could not show the appearance settings")).toBeDefined();
    expect(screen.getByRole("heading", { name: "User settings" })).toBeDefined();
    expect(screen.getByRole("button", { name: "Retry" })).toBeDefined();
  });
});
