import { act, cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { getAuthSessionQueryKey } from "#libs/api";
import { getAuthLogoutMockHandler } from "#libs/api/mock";
import { ana, network, problem } from "#mock/network.ts";
import { renderAt } from "#mock/page.tsx";

afterEach(cleanup);

/** Signs out from the user menu. */
async function signOut() {
  fireEvent.click(await screen.findByRole("button", { name: "User menu of Ana Lima" }));
  fireEvent.click(await screen.findByRole("menuitem", { name: "Sign out" }));
}

/** A logout the test answers: held until `answer()`, which lets it through. */
function slowLogout() {
  let answer: () => void = () => {};
  const answered = new Promise<void>(resolve => (answer = resolve));

  network.use(getAuthLogoutMockHandler(() => answered));

  return { answer: () => answer() };
}

describe("the user menu", () => {
  it("signs out where the page is, asking nothing when nothing is unsaved, then goes to the sign-in", async () => {
    const signedOutAt: string[] = [];

    network.use(
      getAuthLogoutMockHandler(() => {
        signedOutAt.push(router.state.location.href);
      }),
    );

    const router = renderAt("/nowhere?from=menu");

    await signOut();

    await waitFor(() => expect(router.state.location.pathname).toBe("/login"));
    expect(signedOutAt).toEqual(["/nowhere?from=menu"]);
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(screen.queryByText("Could not sign you out. Try again.")).toBeNull();
  });

  it("says why the sign-out failed, and stays where the page is, signed in", async () => {
    network.use(
      getAuthLogoutMockHandler(() => {
        throw problem(503, "the server is shutting down");
      }),
    );

    const router = renderAt("/nowhere?from=menu");

    await signOut();

    expect(await screen.findByText("Could not sign you out. Try again.")).toBeDefined();
    expect(screen.getByText("The server is shutting down.")).toBeDefined();
    expect(router.state.location.href).toBe("/nowhere?from=menu");
    expect(screen.getByRole("button", { name: "User menu of Ana Lima" })).toBeDefined();
  });

  it("shows the sign-out under way, then ends on the sign-in with no session kept, a navigation meanwhile included", async () => {
    const logout = slowLogout();
    const router = renderAt("/nowhere?from=menu");
    const { queryClient } = router.options.context;

    await signOut();

    const item = await screen.findByRole("menuitem", { name: /Signing out…/ });

    expect(item.getAttribute("aria-disabled")).toBe("true");

    // Elsewhere in the app while the server has not answered: the frame reads the session again, still valid.
    await act(() => router.navigate({ href: "/nowhere?from=elsewhere" }));
    expect(queryClient.getQueryData(getAuthSessionQueryKey())).toEqual(ana);

    act(() => logout.answer());

    await waitFor(() => expect(router.state.location.pathname).toBe("/login"));
    expect(queryClient.getQueryData(getAuthSessionQueryKey())).toBeUndefined();
  });
});
