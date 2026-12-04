import { describe, expect, it } from "vitest";
import { readValue } from "#modules/common/helpers/read-value.ts";

describe("readValue", () => {
  it("gives the value of a read and leaves its versions out", () => {
    const read = { value: ["alpha"], versions: [{ kind: "containers", version: "3fc610a21b0dcc9b" }] };

    expect(readValue(read)).toEqual(["alpha"]);
  });
});
