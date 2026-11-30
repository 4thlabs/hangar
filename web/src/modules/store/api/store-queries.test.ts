import { QueryObserver } from "@tanstack/react-query";
import { describe, expect, it, vi } from "vitest";
import { createQueryClient } from "#libs/api";
import { getEditorReadMockHandler } from "#libs/api/mock";
import { countCalls, network } from "#mock/network.ts";
import { storeQueries } from "#modules/store/api/store-queries.ts";

describe("storeQueries", () => {
  it("reads a fresh file anew for each observer, inside the client's default second too", async () => {
    const calls = countCalls();
    const client = createQueryClient();
    const observe = () => new QueryObserver(client, storeQueries.freshFile("alpha", "compose.yml")).subscribe(() => {});

    network.use(getEditorReadMockHandler());

    // The first observer stays: with none, its `gcTime` of 0 would drop the read, which the next would make anyway.
    observe();
    await vi.waitFor(() => expect(calls("GET /api/store/apps/alpha/file")).toBe(1));

    observe();
    await vi.waitFor(() => expect(calls("GET /api/store/apps/alpha/file")).toBe(2));
  });
});
