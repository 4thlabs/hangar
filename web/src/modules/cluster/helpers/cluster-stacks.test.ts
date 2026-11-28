import { describe, expect, it } from "vitest";
import type { StackHealth, SwarmStack } from "#libs/api";
import { validateClusterSearch } from "#modules/cluster/helpers/cluster-search.ts";
import { filterStacks, stackCounts } from "#modules/cluster/helpers/cluster-stacks.ts";

/** A stack of `health`, its tasks on `hostnames`, one each. */
function stack(name: string, health: StackHealth, hostnames: string[], manageable = false): SwarmStack {
  return {
    name,
    health,
    running: hostnames.length,
    desired: health === "partial" ? hostnames.length + 1 : hostnames.length,
    placement: hostnames.map(hostname => ({ nodeId: hostname, hostname, tasks: 1 })),
    manageable,
  };
}

const stacks = [
  stack("miniflux", "partial", ["nas", "pi"], true),
  stack("whoami", "running", ["pi"]),
  stack("glance", "undeployed", [], true),
  stack("traefik", "stopped", []),
];

const names = (kept: readonly SwarmStack[]) => kept.map(kept => kept.name);

describe("the stacks' search", () => {
  it("drops what is no health, origin or column, and keeps the hostnames as written", () => {
    expect(
      validateClusterSearch({ health: "partial,unknown", origin: "mine,hangar", node: "nas", sort: "-bogus", q: 3 }),
    ).toEqual({ health: "partial", origin: "hangar", node: "nas" });
  });

  it("keeps the stacks of the healths, nodes and origins ticked, an empty one being no filter", () => {
    expect(names(filterStacks(stacks, {}))).toEqual(["glance", "miniflux", "traefik", "whoami"]);
    expect(names(filterStacks(stacks, { health: "partial,running" }))).toEqual(["miniflux", "whoami"]);
    expect(names(filterStacks(stacks, { node: "pi" }))).toEqual(["miniflux", "whoami"]);
    expect(names(filterStacks(stacks, { origin: "hangar", node: "nas" }))).toEqual(["miniflux"]);
  });

  it("sorts by health from the best, ties by name, and by the nodes its tasks run on", () => {
    expect(names(filterStacks(stacks, { sort: "health" }))).toEqual(["whoami", "miniflux", "traefik", "glance"]);
    expect(names(filterStacks(stacks, { sort: "-nodes" }))).toEqual(["miniflux", "whoami", "glance", "traefik"]);
  });

  it("counts the stacks each option keeps, a node by the stacks with a task on it", () => {
    const counts = stackCounts(stacks);

    expect(counts.node.get("pi")).toBe(2);
    expect(counts.origin.get("hangar")).toBe(2);
    expect(counts.health.get("undeployed")).toBe(1);
  });
});
