import type { QueryClient } from "@tanstack/react-query";
import { act, cleanup, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { getWidgetsPlacementsMockHandler } from "#libs/api/mock";
import { countCalls, network } from "#mock/network.ts";
import { renderAt, unrenderedAt } from "#mock/page.tsx";
import { notificationsQueries } from "#modules/notifications/api/notifications-queries.ts";

/** What `/` calls: a dashboard with no widget. */
const dashboard = [getWidgetsPlacementsMockHandler([])];

/** Whether the bell's list is read or being read. */
function listRead(queryClient: QueryClient) {
  const state = queryClient.getQueryState(notificationsQueries.list().queryKey);

  return state?.status === "success" || state?.fetchStatus === "fetching";
}

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("the app's frame", () => {
  it("starts the read of the bell's list from its loader, before the frame renders", async () => {
    const { queryClient, router } = unrenderedAt("/");

    await router.load();

    expect(listRead(queryClient)).toBe(true);
  });

  it("starts the read of the bell's list as a page inside the frame is preloaded", async () => {
    const { queryClient, router } = unrenderedAt("/login");

    await router.load();
    expect(listRead(queryClient)).toBe(false);

    await router.preloadRoute({ to: "/" });

    expect(listRead(queryClient)).toBe(true);
  });

  it("reads the bell's list once as the frame's loader runs again past 15 seconds, until a change makes it stale", async () => {
    vi.useFakeTimers({ toFake: ["Date"], shouldAdvanceTime: true });

    const calls = countCalls();

    network.use(...dashboard);

    const router = renderAt("/");
    const { queryClient } = router.options.context;

    await screen.findByRole("button", { name: "Notifications" });
    await waitFor(() =>
      expect(queryClient.getQueryState(notificationsQueries.list().queryKey)?.status).toBe("success"),
    );

    // Past the client's `staleTime`, which would read the list again at the loader's next run.
    vi.setSystemTime(Date.now() + 16_000);

    // The router runs the frame's loader again on a navigation to the page shown, and on `invalidate()`, as the error
    // page's retry calls it; not on a navigation to another page inside the frame, nor on a hover.
    await router.preloadRoute({ to: "/$", params: { _splat: "nowhere" } });
    await act(() => router.navigate({ to: "/$", params: { _splat: "nowhere" } }));
    await screen.findByRole("heading", { name: "Page not found" });
    await act(() => router.navigate({ to: "/$", params: { _splat: "nowhere" } }));
    await act(() => router.invalidate());
    // A task later: a read the loader started has started by then.
    await act(() => new Promise(resolve => setTimeout(resolve, 0)));

    expect(calls("GET /api/notifications")).toBe(1);

    await act(() => queryClient.invalidateQueries({ queryKey: notificationsQueries.list().queryKey }));

    expect(calls("GET /api/notifications")).toBe(2);
  });
});
