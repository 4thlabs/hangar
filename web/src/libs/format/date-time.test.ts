import { describe, expect, it } from "vitest";
import { dateTime, shortDateTime } from "./date-time.ts";

const time = "2026-11-28T12:00:07Z";

describe("dateTime", () => {
  it("writes a time of the server as a medium date and a time to the second", () => {
    expect(dateTime(time)).toMatch(/^[A-Z][a-z]{2} \d{1,2}, 2026, \d{1,2}:\d{2}:07\s[AP]M$/u);
  });
});

describe("shortDateTime", () => {
  it("writes a time of the server as a medium date and a time to the minute", () => {
    expect(shortDateTime(time)).toMatch(/^[A-Z][a-z]{2} \d{1,2}, 2026, \d{1,2}:\d{2}\s[AP]M$/u);
  });
});
