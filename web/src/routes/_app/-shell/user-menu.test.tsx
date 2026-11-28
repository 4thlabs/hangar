import { cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { getAuthLogoutMockHandler } from "#libs/api/mock";
import { countCalls, network, problem } from "#mock/network.ts";
import { renderAt } from "#mock/page.tsx";

afterEach(cleanup);

/** Signs out from the user menu. */
async function signOut() {
  fireEvent.click(await screen.findByRole("button", { name: "User menu of Ana Lima" }));
  fireEvent.click(await screen.findByRole("menuitem", { name: "Sign out" }));
}

describe("the user menu", () => {
  it("signs out once the page went to the sign-in", async () => {
    const calls = countCalls();
    const signedOutAt: string[] = [];

    network.use(
      getAuthLogoutMockHandler(() => {
        signedOutAt.push(router.state.location.pathname);
      }),
    );

    const router = renderAt("/nowhere?from=menu");

    await signOut();

    await waitFor(() => expect(calls("POST /api/auth/logout")).toBe(1));
    expect(signedOutAt).toEqual(["/login"]);
    expect(router.state.location.pathname).toBe("/login");
    expect(screen.queryByText("Could not sign you out. Try again.")).toBeNull();
  });

  it("goes back to the page it left, and says why, when the sign-out fails", async () => {
    network.use(
      getAuthLogoutMockHandler(() => {
        throw problem(503, "the server is shutting down");
      }),
    );

    const router = renderAt("/nowhere?from=menu");

    await signOut();

    expect(await screen.findByText("Could not sign you out. Try again.")).toBeDefined();
    expect(screen.getByText("The server is shutting down.")).toBeDefined();
    await waitFor(() => expect(router.state.location.href).toBe("/nowhere?from=menu"));
    // The user is still signed in: the frame shows them.
    expect(await screen.findByRole("button", { name: "User menu of Ana Lima" })).toBeDefined();
  });
});
