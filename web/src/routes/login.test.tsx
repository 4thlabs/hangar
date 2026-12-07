import type { QueryClient } from "@tanstack/react-query";
import { act, cleanup, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { getAuthOptionsMockHandler, getAuthSessionMockHandler, getWidgetsPlacementsMockHandler } from "#libs/api/mock";
import { countCalls, network, unauthorized } from "#mock/network.ts";
import { heldRead, leavingFor, renderAt, unrenderedAt } from "#mock/page.tsx";
import { authQueries } from "#modules/auth/api/auth-queries.ts";

/** What `/` calls: a dashboard with no widget. */
const dashboard = [getWidgetsPlacementsMockHandler([])];

/** A session the server refuses, as for a browser that never signed in. */
const signedOut = getAuthSessionMockHandler(() => {
  throw unauthorized();
});

/** Whether the sign-in options are read or being read. */
function signInOptionsRead(queryClient: QueryClient) {
  const state = queryClient.getQueryState(authQueries.options().queryKey);

  return state?.status === "success" || state?.fetchStatus === "fetching";
}

afterEach(() => {
  cleanup();
});

describe("/login", () => {
  it("keeps the page it leaves until the sign-in options are read, then offers them", async () => {
    const read = heldRead();

    network.use(
      ...dashboard,
      getAuthOptionsMockHandler(async () => {
        await read.hold();

        return { oidc: true };
      }),
    );

    const page = await leavingFor("/login");

    await read.asked();
    expect(page.isLeftShown()).toBe(true);

    await read.release();

    // The provider's link, there as the page shows: not added a moment later.
    expect(await screen.findByRole("link", { name: "Sign in with single sign-on" })).toBeDefined();
    expect(page.isLeftShown()).toBe(false);
    expect(page.pendings()).toEqual([]);
  });

  it("starts the read of the sign-in options from its loader, before the page renders", async () => {
    const { queryClient, router } = unrenderedAt("/login");

    await router.load();

    expect(signInOptionsRead(queryClient)).toBe(true);
  });

  it("starts the read of the sign-in options as the session's guard sends a page to /login", async () => {
    network.use(signedOut);

    const { queryClient, router } = unrenderedAt("/");

    await router.load();

    expect(router.state.location.pathname).toBe("/login");
    expect(signInOptionsRead(queryClient)).toBe(true);
  });

  it("starts the read of the sign-in options as /login is preloaded", async () => {
    network.use(...dashboard);

    const { queryClient, router } = unrenderedAt("/");

    await router.load();
    expect(signInOptionsRead(queryClient)).toBe(false);

    await router.preloadRoute({ to: "/login" });

    expect(signInOptionsRead(queryClient)).toBe(true);
  });

  it("reads the sign-in options once, its loader's read kept for the page", async () => {
    const calls = countCalls();

    network.use(...dashboard);

    const router = renderAt("/");

    await screen.findByRole("button", { name: "User menu of Ana Lima" });
    await router.preloadRoute({ to: "/login" });
    // The loader's read answered, so that the page's own could only be a second one.
    await waitFor(() =>
      expect(router.options.context.queryClient.getQueryState(authQueries.options().queryKey)?.status).toBe("success"),
    );

    await act(() => router.navigate({ to: "/login" }));
    await screen.findByRole("heading", { name: "Sign in to Hangar" });
    // A task later: a read the page started as it mounted has started by then.
    await act(() => new Promise(resolve => setTimeout(resolve, 0)));

    expect(calls("GET /api/auth/options")).toBe(1);
  });
});
