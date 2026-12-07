import type { QueryClient } from "@tanstack/react-query";
import { describe, expect, it } from "vitest";
import { unrenderedAt } from "#mock/page.tsx";
import { notificationsQueries } from "#modules/notifications/api/notifications-queries.ts";

/** Whether the bell's list is read or being read. */
function listRead(queryClient: QueryClient) {
  const state = queryClient.getQueryState(notificationsQueries.list().queryKey);

  return state?.status === "success" || state?.fetchStatus === "fetching";
}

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
});
