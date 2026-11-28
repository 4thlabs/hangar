import { describe, expect, it } from "vitest";
import type { SwarmCluster, SwarmNode } from "#libs/api";
import { faultTolerance, nodeConfirmation } from "#modules/cluster/helpers/node-confirmation.ts";

/** A node `id`, of `role`, running `tasks`. */
function node(id: string, role: SwarmNode["role"], tasks: number): SwarmNode {
  return {
    id,
    hostname: id,
    role,
    status: "ready",
    availability: "active",
    isRaftMember: role !== "worker",
    cpus: 4,
    memoryBytes: 8 * 1024 ** 3,
    engineVersion: "29.0.0",
    labels: {},
    engineLabels: {},
    tasks,
    actions: [],
  };
}

/** A cluster of three managers, `nas` the one the server runs on. */
const cluster: SwarmCluster = {
  id: "c1",
  currentNodeId: "nas",
  managers: 3,
  faultTolerance: 1,
  nodes: [node("nas", "leader", 2), node("pi", "manager", 1), node("zeta", "manager", 0)],
  stacks: [],
};

describe("the confirmation of a node action", () => {
  it("counts the managers that can fail as the server does", () => {
    expect([1, 2, 3, 4, 5].map(faultTolerance)).toEqual([0, 0, 1, 1, 2]);
  });

  it("says what a demotion costs the quorum, and Hangar its view when it runs on the node", () => {
    const confirmation = nodeConfirmation(cluster, node("nas", "leader", 2), "demote");

    expect(confirmation.title).toBe("Demote nas?");
    expect(confirmation.sentences).toEqual([
      "nas will become a worker again.",
      "The cluster will then tolerate 0 manager failures.",
      "Hangar runs on this node: as a worker, it will no longer see the cluster.",
    ]);

    expect(confirmation.destructive).toBe(true);
  });

  it("says where a drained node's tasks go, by their number", () => {
    const sentence = (tasks: number) => nodeConfirmation(cluster, node("pi", "manager", tasks), "drain").sentences[0];

    expect(sentence(0)).toBe("No task runs on pi. No new task will be scheduled on it.");
    expect(sentence(1)).toBe("The task of pi will move to another node. No new task will be scheduled on it.");
    expect(sentence(3)).toBe("The 3 tasks of pi will move to the other nodes. No new task will be scheduled on it.");
  });

  it("counts a promotion in the tolerance after it", () => {
    const confirmation = nodeConfirmation({ ...cluster, managers: 4 }, node("w", "worker", 0), "promote");

    expect(confirmation.sentences[1]).toBe("The cluster will then tolerate 2 manager failures.");
    expect(confirmation.destructive).toBe(false);
  });
});
