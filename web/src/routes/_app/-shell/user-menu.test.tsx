import { QueryObserver } from "@tanstack/react-query";
import { act, cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { getAuthSessionQueryKey } from "#libs/api";
import { getAuthLogoutMockHandler, getAuthOptionsMockHandler } from "#libs/api/mock";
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

  it("shows the sign-in's options once signed out, read on the way to the sign-in", async () => {
    let answerOptions: () => void = () => {};
    const optionsAnswered = new Promise<void>(resolve => (answerOptions = resolve));

    network.use(
      getAuthLogoutMockHandler(),
      getAuthOptionsMockHandler(async () => {
        await optionsAnswered;

        return { oidc: true };
      }),
    );

    const router = renderAt("/nowhere?from=menu");

    await signOut();
    await waitFor(() => expect(router.state.location.pathname).toBe("/login"));

    // Answered only once the page is on the sign-in, its read under way while the client was emptied.
    act(() => answerOptions());

    expect(await screen.findByRole("link", { name: "Sign in with single sign-on" })).toBeDefined();
  });

  it("forgets the session and the pages' reads once signed out, their observers still there", async () => {
    network.use(getAuthLogoutMockHandler());

    const router = renderAt("/nowhere?from=menu");
    const { queryClient } = router.options.context;

    await screen.findByRole("button", { name: "User menu of Ana Lima" });

    // Observed by no page of the router's: the client cannot tell they belong to a page left.
    new QueryObserver(queryClient, { queryKey: getAuthSessionQueryKey(), enabled: false }).subscribe(() => {});
    new QueryObserver(queryClient, { queryKey: ["read", "page"], queryFn: () => "the user's" }).subscribe(() => {});
    await waitFor(() => expect(queryClient.getQueryData(["read", "page"])).toBe("the user's"));

    await signOut();

    await waitFor(() => expect(router.state.location.pathname).toBe("/login"));
    expect(queryClient.getQueryData(getAuthSessionQueryKey())).toBeUndefined();
    expect(queryClient.getQueryData(["read", "page"])).toBeUndefined();
  });
});
