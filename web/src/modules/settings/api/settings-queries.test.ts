import { MutationObserver, QueryClientProvider, QueryObserver } from "@tanstack/react-query";
import { act, render, renderHook } from "@testing-library/react";
import { Activity, createElement, type ReactNode } from "react";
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

  it("reads nothing again as its effect runs again with no other sync", async () => {
    const { calls, client, stop } = await dockerShown();

    function SyncEnd({ isRunning }: { isRunning: boolean }) {
      useSyncEnd(isRunning);

      return null;
    }

    const page = (mode: "visible" | "hidden", isRunning: boolean) =>
      createElement(
        QueryClientProvider,
        { client },
        createElement(Activity, { mode, children: createElement(SyncEnd, { isRunning }) }),
      );

    const { rerender } = render(page("visible", true));

    rerender(page("visible", false));
    await vi.waitFor(() => expect(calls("GET /api/docker/apps")).toBe(2));
    await vi.waitFor(() => expect(client.isFetching()).toBe(0));
    // The end is forgotten once its reads are in.
    await act(async () => {});

    // Hidden, the effect is gone; shown again, it runs again.
    const invalidate = vi.spyOn(client, "invalidateQueries");

    rerender(page("hidden", false));
    rerender(page("visible", false));

    expect(invalidate).not.toHaveBeenCalled();
    stop();
  });
});
