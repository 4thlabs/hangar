import { MutationObserver, QueryClientProvider, QueryObserver } from "@tanstack/react-query";
import { renderHook } from "@testing-library/react";
import { createElement, type ReactNode } from "react";
import { describe, expect, it, vi } from "vitest";
import { createQueryClient, getHealthCheckQueryKey, getHealthCheckQueryOptions } from "#libs/api";
import { getConfigSaveMockHandler, getDockerProjectsMockHandler, getHealthCheckMockHandler } from "#libs/api/mock";
import { countCalls, network } from "#mock/network.ts";
import { dockerQueries } from "#modules/common/api/docker-queries.ts";
import { readServerVersion, settingsMutations } from "#modules/settings/api/settings-queries.ts";
import { useSyncEnd } from "#modules/settings/hooks/use-sync-end.ts";

/** A client whose apps a page shows, once read, and the calls made: its `stop` ends the page's poll. */
async function dockerShown() {
  const calls = countCalls();
  const client = createQueryClient();

  network.use(getDockerProjectsMockHandler([]));

  const stop = new QueryObserver(client, dockerQueries.projects()).subscribe(() => {});

  await vi.waitFor(() => expect(calls("GET /api/docker/apps")).toBe(1));

  return { calls, client, stop };
}

describe("settingsMutations", () => {
  it("reads Docker again at once after a save of hangar.yml", async () => {
    const { calls, client, stop } = await dockerShown();

    network.use(getConfigSaveMockHandler());
    await new MutationObserver(client, settingsMutations.saveConfig()).mutate({ data: { source: "users: []\n" } });

    await vi.waitFor(() => expect(calls("GET /api/docker/apps")).toBe(2));
    stop();
  });
});

describe("useSyncEnd", () => {
  it("reads Docker again once a sync ends", async () => {
    const { calls, client, stop } = await dockerShown();
    const wrapper = ({ children }: { children: ReactNode }) => createElement(QueryClientProvider, { client }, children);

    const { rerender } = renderHook(({ isRunning }) => useSyncEnd(isRunning), {
      wrapper,
      initialProps: { isRunning: true },
    });

    rerender({ isRunning: false });

    await vi.waitFor(() => expect(calls("GET /api/docker/apps")).toBe(2));
    stop();
  });
});

describe("readServerVersion", () => {
  it("reads the version under a key of its own, leaving the options of any other read of /health as they were", async () => {
    const client = createQueryClient();

    network.use(getHealthCheckMockHandler({ version: "2.1.1-dev" }));
    await client.prefetchQuery(getHealthCheckQueryOptions());

    const shared = client.getQueryCache().find({ queryKey: getHealthCheckQueryKey(), exact: true });
    const gcTime = shared?.options.gcTime;

    expect(await readServerVersion(client)).toBe("2.1.1-dev");
    expect(shared?.options.gcTime).toBe(gcTime);
    expect(gcTime).not.toBe(0);
  });
});
