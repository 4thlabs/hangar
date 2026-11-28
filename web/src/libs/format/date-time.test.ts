import { describe, expect, it } from "vitest";
import { dateTime, shortDateTime } from "./date-time.ts";

// Noon in UTC is the same day in every time zone the tests may run in.
const noon = "2026-11-28T12:00:07Z";

describe("dateTime", () => {
  it("writes a time of the server as a medium date and a time to the second", () => {
    const written = dateTime(noon);

    expect(written).toContain("Nov 28, 2026");
    expect(written).toMatch(/\d{1,2}:\d{2}:07\s[AP]M$/u);
  });
});

describe("shortDateTime", () => {
  it("writes a time of the server as a medium date and a time to the minute", () => {
    const written = shortDateTime(noon);

    expect(written).toContain("Nov 28, 2026");
    expect(written).toMatch(/\d{1,2}:\d{2}\s[AP]M$/u);
  });
});
