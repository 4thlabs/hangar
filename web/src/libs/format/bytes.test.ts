import { describe, expect, it } from "vitest";
import { bytes } from "./bytes.ts";

describe("bytes", () => {
  it("writes a size in binary units, the largest it is at least one of", () => {
    expect(bytes(512)).toBe("512 B");
    expect(bytes(1536)).toBe("1.5 KiB");
    expect(bytes(734_003_200)).toBe("700 MiB");
    expect(bytes(4_509_715_660)).toBe("4.2 GiB");
  });

  it("crosses into tebibytes rather than reading 1,422 GiB", () => {
    expect(bytes(1_526_860_157_747)).toBe("1.4 TiB");
  });

  it("writes no size as zero bytes", () => {
    expect(bytes(0)).toBe("0 B");
  });
});
