import { describe, expect, it } from "vitest";
import {
  changesNothing,
  exampleConstraintOf,
  isLabelKey,
  isLabelValue,
  labelChanges,
  labelProblem,
  labelRows,
} from "#modules/cluster/helpers/node-label-edit.ts";

describe("the labels of a node, as lines", () => {
  it("checks a key and a value as the server does", () => {
    expect(["gpu", "storage.type", "a-b", "9", "a".repeat(128)].every(isLabelKey)).toBe(true);
    expect(["", "-gpu", "gpu type", "café", "a".repeat(129)].some(isLabelKey)).toBe(false);
    expect(["", "nvidia", "café", "é".repeat(255)].every(isLabelValue)).toBe(true);
    expect(["two\nlines", "a".repeat(256)].some(isLabelValue)).toBe(false);
  });

  it("sends what changed alone: a label set anew, a label dropped, none left as it was", () => {
    const labels = { gpu: "nvidia", zone: "attic", disk: "ssd" };
    const rows = labelRows(labels).filter(row => row.key !== "zone");

    rows[0] = { ...rows[0]!, value: "nvme" };
    rows.push({ id: 9, key: " new ", value: " 1 " }, { id: 10, key: "", value: "" });

    expect(labelChanges(labels, rows)).toEqual({ set: { disk: "nvme", new: "1" }, remove: ["zone"] });
    expect(changesNothing(labelChanges(labels, labelRows(labels)))).toBe(true);
  });

  it("refuses a line that is no label, and every line but the first of a key", () => {
    const rows = [
      { id: 0, key: "gpu", value: "a" },
      { id: 1, key: "gpu", value: "b" },
      { id: 2, key: "bad key", value: "" },
      { id: 3, key: "", value: "" },
    ];

    expect(rows.map(row => labelProblem(row, rows))).toEqual([null, "duplicate", "invalid", null]);
  });

  it("shows a constraint on the first valid line with a value, else an example", () => {
    expect(exampleConstraintOf([{ id: 0, key: "gpu", value: "nvidia" }])).toBe("node.labels.gpu == nvidia");
    expect(exampleConstraintOf([{ id: 0, key: "gpu", value: "" }])).toBe("node.labels.disk == ssd");
  });
});
