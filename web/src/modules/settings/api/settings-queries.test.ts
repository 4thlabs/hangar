import { MutationObserver, QueryClientProvider, QueryObserver } from "@tanstack/react-query";
import { renderHook } from "@testing-library/react";
import { createElement, type ReactNode } from "react";
import { describe, expect, it, vi } from "vitest";
import { createQueryClient } from "#libs/api";
import { getConfigSaveMockHandler, getDockerProjectsMockHandler } from "#libs/api/mock";
import { countCalls, network, versioned } from "#mock/network.ts";
import { dockerQueries } from "#modules/common/api/docker-queries.ts";
import { settingsMutations } from "#modules/settings/api/settings-queries.ts";
import { useSyncEnd } from "#modules/settings/hooks/use-sync-end.ts";

/** A client whose apps a page shows, once read, and the calls made: its `stop` ends the page's observer. */
async function dockerShown() {
  const calls = countCalls();
  const client = createQueryClient();

  network.use(getDockerProjectsMockHandler(versioned([])));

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
  it("reads Docker again once each sync ends", async () => {
    const { calls, client, stop } = await dockerShown();
    const wrapper = ({ children }: { children: ReactNode }) => createElement(QueryClientProvider, { client }, children);

    const { rerender } = renderHook(({ isRunning }) => useSyncEnd(isRunning), {
      wrapper,
      initialProps: { isRunning: true },
    });

    rerender({ isRunning: false });
    await vi.waitFor(() => expect(calls("GET /api/docker/apps")).toBe(2));

    rerender({ isRunning: true });
    rerender({ isRunning: false });
    await vi.waitFor(() => expect(calls("GET /api/docker/apps")).toBe(3));
    stop();
  });
});
