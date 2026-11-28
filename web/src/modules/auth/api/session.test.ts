import { QueryClient, QueryObserver } from "@tanstack/react-query";
import { isRedirect } from "@tanstack/react-router";
import { describe, expect, it, vi } from "vitest";
import { getAuthOptionsQueryKey, getAuthSessionQueryKey } from "#libs/api";
import { getAuthSessionMockHandler } from "#libs/api/mock";
import { network, problem, unauthorized } from "#mock/network.ts";
import { Session } from "./session.ts";

/** A router at `pathname`, whose navigations are recorded. */
function routerAt(pathname: string) {
  return { state: { location: { pathname } }, navigate: vi.fn(async () => {}) };
}

/** A query client that asks no query again, so that a failure is the test's at once. */
function queryClient() {
  return new QueryClient({ defaultOptions: { queries: { retry: false } } });
}

describe("Session.require", () => {
  it("gives the signed-in user", async () => {
    network.use(getAuthSessionMockHandler({ name: "Ana", email: "ana@example.com" }));

    await expect(new Session(queryClient()).require()).resolves.toEqual({ name: "Ana", email: "ana@example.com" });
  });

  it("sends a page whose session the server refuses with a 401 to /login", async () => {
    network.use(
      getAuthSessionMockHandler(() => {
        throw unauthorized();
      }),
    );

    const refusal = await new Session(queryClient()).require().catch((error: unknown) => error);

    expect(isRedirect(refusal) && refusal.options.to).toBe("/login");
  });
});

describe("Session.signedOut", () => {
  it("forgets the session and goes to /login", () => {
    const client = queryClient();
    const router = routerAt("/apps");

    client.setQueryData(getAuthSessionQueryKey(), { name: "Ana", email: "ana@example.com" });
    new Session(client).signedOut(router);

    expect(client.getQueryData(getAuthSessionQueryKey())).toBeUndefined();
    expect(router.navigate).toHaveBeenCalledWith({ to: "/login" });
  });

  it("forgets the rest of what the user read once the page went to /login, but the sign-in's options", async () => {
    const client = queryClient();
    let arrive: () => void = () => {};
    const router = { ...routerAt("/apps"), navigate: vi.fn(() => new Promise<void>(resolve => (arrive = resolve))) };

    client.setQueryData(getAuthSessionQueryKey(), { name: "Ana", email: "ana@example.com" });
    client.setQueryData(["api", "docker", "apps"], ["the user's"]);
    client.setQueryData(getAuthOptionsQueryKey(), { oidc: true });
    new Session(client).signedOut(router);

    // The page is still there, which a guard may keep on Stay: only the session is gone yet.
    expect(client.getQueryData(getAuthSessionQueryKey())).toBeUndefined();
    expect(client.getQueryData(["api", "docker", "apps"])).toEqual(["the user's"]);

    arrive();

    await vi.waitFor(() => expect(client.getQueryData(["api", "docker", "apps"])).toBeUndefined());
    expect(client.getQueryData(getAuthOptionsQueryKey())).toEqual({ oidc: true });
  });

  it("stays on /login, where a wrong password is a 401 too", () => {
    const router = routerAt("/login");

    new Session(queryClient()).signedOut(router);

    expect(router.navigate).not.toHaveBeenCalled();
  });
});

describe("Session.forgetUser", () => {
  it("forgets the session, every read but the sign-in's options, and every mutation, observed or not", () => {
    const client = queryClient();

    client.setQueryData(getAuthSessionQueryKey(), { name: "Ana", email: "ana@example.com" });
    client.setQueryData(["api", "docker", "apps"], ["the user's"]);
    client.setQueryData(getAuthOptionsQueryKey(), { oidc: true });
    new QueryObserver(client, { queryKey: ["api", "docker", "apps"], enabled: false }).subscribe(() => {});
    client.getMutationCache().build(client, { mutationKey: ["saved"] });

    new Session(client).forgetUser();

    expect(
      client
        .getQueryCache()
        .getAll()
        .map(query => query.queryKey),
    ).toEqual([getAuthOptionsQueryKey()]);

    expect(client.getMutationCache().getAll()).toEqual([]);
  });
});

describe("Session.forgetFailure", () => {
  it("forgets a read that failed, so that the session is asked for again", async () => {
    const client = queryClient();
    const session = new Session(client);

    network.use(
      getAuthSessionMockHandler(() => {
        throw problem(500, "the database is locked");
      }),
    );

    await expect(session.require()).rejects.toMatchObject({ status: 500 });
    session.forgetFailure();

    expect(client.getQueryState(getAuthSessionQueryKey())).toBeUndefined();

    network.use(getAuthSessionMockHandler({ name: "Ana", email: "ana@example.com" }));

    await expect(session.require()).resolves.toEqual({ name: "Ana", email: "ana@example.com" });
  });

  it("keeps a session that was read", () => {
    const client = queryClient();

    client.setQueryData(getAuthSessionQueryKey(), { name: "Ana", email: "ana@example.com" });
    new Session(client).forgetFailure();

    expect(client.getQueryData(getAuthSessionQueryKey())).toEqual({ name: "Ana", email: "ana@example.com" });
  });
});
