import { describe, expect, it } from "vitest";
import { ApiError } from "#libs/api";
import { isUnknownProject } from "./project-errors.ts";

/** An error the server answered with the problem of `code`, whose members are `params`. */
function coded(status: number, code: string, params: Record<string, unknown>) {
  return new ApiError(status, { type: `/problems/${code}`, status, detail: `the message of ${code}`, ...params });
}

describe("isUnknownProject", () => {
  it("knows an app that is not installed by its code", () => {
    expect(isUnknownProject(coded(404, "docker.unknown_project", { project: "beta" }))).toBe(true);
  });

  it("takes no other 404 for one, nor an error that is not the server's", () => {
    const uncoded = new ApiError(404, { type: "about:blank", title: "Not Found", status: 404, detail: "no route" });

    expect(isUnknownProject(coded(404, "store.unknown_app", { app: "beta" }))).toBe(false);
    expect(isUnknownProject(uncoded)).toBe(false);
    expect(isUnknownProject(new Error("docker.unknown_project"))).toBe(false);
  });
});
