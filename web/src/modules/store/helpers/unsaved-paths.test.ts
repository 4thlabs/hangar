import { describe, expect, it } from "vitest";
import { unsavedPathsText } from "#modules/store/helpers/unsaved-paths.ts";

describe("unsavedPathsText", () => {
  it("names one file alone", () => {
    expect(unsavedPathsText(new Set(["compose.yml"]))).toBe("compose.yml");
  });

  it("names several in the order of their paths, joined as a list", () => {
    expect(unsavedPathsText(new Set(["config/settings.yml", ".env", "compose.yml"]))).toBe(
      ".env, compose.yml, and config/settings.yml",
    );
  });
});
