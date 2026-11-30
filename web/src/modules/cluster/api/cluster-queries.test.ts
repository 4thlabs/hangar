import { QueryObserver } from "@tanstack/react-query";
import { describe, expect, it, vi } from "vitest";
import { createQueryClient } from "#libs/api";
import { getSwarmJoinCommandsMockHandler } from "#libs/api/mock";
import { countCalls, network } from "#mock/network.ts";
import { clusterQueries } from "#modules/cluster/api/cluster-queries.ts";

describe("clusterQueries", () => {
  it("reads the join commands anew for each observer, inside the client's default second too", async () => {
    const calls = countCalls();
    const client = createQueryClient();
    const observe = () => new QueryObserver(client, clusterQueries.joinCommands()).subscribe(() => {});

    network.use(getSwarmJoinCommandsMockHandler());

    // The first observer stays: with none, its `gcTime` of 0 would drop the read, which the next would make anyway.
    observe();
    await vi.waitFor(() => expect(calls("GET /api/docker/swarm/join-commands")).toBe(1));

    observe();
    await vi.waitFor(() => expect(calls("GET /api/docker/swarm/join-commands")).toBe(2));
  });
});
