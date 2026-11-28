import { act, cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { getAuthLoginMockHandler, getAuthLogoutMockHandler } from "#libs/api/mock";
import { ana, countCalls, network, problem } from "#mock/network.ts";
import { renderAt } from "#mock/page.tsx";

afterEach(cleanup);

/** Signs out from the user menu. */
async function signOut() {
  fireEvent.click(await screen.findByRole("button", { name: "User menu of Ana Lima" }));
  fireEvent.click(await screen.findByRole("menuitem", { name: "Sign out" }));
}

/** A logout the test answers: `answer()` lets it through, `refuse()` fails it with a 503. */
function slowLogout(events: string[]) {
  let settle: (refused: boolean) => void = () => {};
  const answered = new Promise<boolean>(resolve => (settle = resolve));

  network.use(
    getAuthLogoutMockHandler(async () => {
      events.push("logout sent");

      const refused = await answered;

      events.push("logout answered");

      if (refused) {
        throw problem(503, "the server is shutting down");
      }
    }),
  );

  return { answer: () => settle(false), refuse: () => settle(true) };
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

  it("sends a sign-in made while the sign-out runs only once it answered", async () => {
    const events: string[] = [];
    const logout = slowLogout(events);

    network.use(
      getAuthLoginMockHandler(() => {
        events.push("login sent");

        // Refused, so that the page stays on the sign-in.
        throw problem(401, "invalid credentials");
      }),
    );

    const router = renderAt("/nowhere?from=menu");

    await signOut();
    await waitFor(() => expect(events).toEqual(["logout sent"]));
    expect(router.state.location.pathname).toBe("/login");

    fireEvent.change(await screen.findByLabelText("Email"), { target: { value: ana.email } });
    fireEvent.change(screen.getByLabelText("Password"), { target: { value: "a password" } });
    fireEvent.click(screen.getByRole("button", { name: "Sign in" }));

    // Pending, and not sent, while the sign-out runs.
    expect(await screen.findByRole("button", { name: /Signing in…/ })).toBeDefined();
    expect(events).toEqual(["logout sent"]);

    act(() => logout.answer());

    await waitFor(() => expect(events).toEqual(["logout sent", "logout answered", "login sent"]));
  });

  it("says why a sign-out failed late but stays where the page went since", async () => {
    const events: string[] = [];
    const logout = slowLogout(events);
    const router = renderAt("/nowhere?from=menu");

    await signOut();
    await waitFor(() => expect(events).toEqual(["logout sent"]));
    await act(() => router.navigate({ href: "/nowhere?from=elsewhere" }));

    act(() => logout.refuse());

    expect(await screen.findByText("Could not sign you out. Try again.")).toBeDefined();
    expect(router.state.location.href).toBe("/nowhere?from=elsewhere");
  });
});
