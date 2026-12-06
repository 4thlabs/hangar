import { describe, expect, it } from "vitest";
import type { AppFileList, StoreApp } from "#libs/api";
import { appName } from "./app-name.ts";

const alpha: StoreApp = { id: "alpha", name: "Alpha", icon: null, installed: true, swarmReady: false, url: null };
const files: AppFileList = { app: { ...alpha, name: "Alpha renamed" }, files: ["compose.yml"] };

describe("appName", () => {
  it("takes the name the app's files give, then the store's apps, then the id", () => {
    const apps = { apps: [alpha], counts: { installed: 1, available: 0 } };

    expect(appName("alpha", files, apps)).toBe("Alpha renamed");
    expect(appName("alpha", undefined, apps)).toBe("Alpha");
    expect(appName("beta", undefined, apps)).toBe("beta");
    expect(appName("alpha", undefined, undefined)).toBe("alpha");
  });
});
