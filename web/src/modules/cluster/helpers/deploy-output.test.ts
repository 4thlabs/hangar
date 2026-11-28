import { describe, expect, it } from "vitest";
import { applyDeployEvents, emptyDeployOutput } from "#modules/cluster/helpers/deploy-output.ts";

describe("the output of a deploy", () => {
  it("keeps its command line, its lines, and how it ended", () => {
    const output = applyDeployEvents(emptyDeployOutput, [
      { kind: "started", commandLine: "docker stack deploy miniflux" },
      { kind: "line", line: "Creating service miniflux_db" },
      { kind: "line", line: "overall progress: 1 out of 1 tasks" },
    ]);

    const ended = applyDeployEvents(output, [{ kind: "end", error: null }]);

    expect(output).toEqual({
      commandLine: "docker stack deploy miniflux",
      lines: ["Creating service miniflux_db", "overall progress: 1 out of 1 tasks"],
      end: null,
    });

    expect(ended.end).toEqual({ error: null });
    expect(ended.lines).toBe(output.lines);
  });
});
