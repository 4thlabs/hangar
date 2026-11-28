import { describe, expect, it } from "vitest";
import { formatCount } from "./widget-format.ts";

describe("formatCount", () => {
  it("groups the thousands and says one thing in the singular", () => {
    expect(formatCount(1, "repo", "repos")).toBe("1 repo");
    expect(formatCount(1234, "repo", "repos")).toBe("1,234 repos");
  });
});
