import { describe, expect, it } from "vitest";
import { dateTime } from "./date-time.ts";

describe("dateTime", () => {
  it("writes a time of the server as a medium date and a time to the second", () => {
    // Noon in UTC is the same day in every time zone the tests may run in.
    const written = dateTime("2026-11-28T12:00:07Z");

    expect(written).toContain("Nov 28, 2026");
    expect(written).toMatch(/\d{1,2}:\d{2}:07\s[AP]M$/u);
  });
});
