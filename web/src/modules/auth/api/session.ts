import { hashKey, type QueryClient } from "@tanstack/react-query";
import { redirect } from "@tanstack/react-router";
import {
  getAuthOptionsQueryKey,
  getAuthSessionQueryKey,
  getAuthSessionQueryOptions,
  isUnauthorized,
  type SessionUser,
} from "#libs/api";

/** The path of the sign-in page. */
export const loginPath = "/login";

/**
 * How long the session the query client keeps is taken as current. A navigation past it asks the server again, in the
 * background, which renews a session a day old: one in use does not expire.
 */
const freshness = 5 * 60 * 1000;

/** What the session needs of the router: where it is, and how to go elsewhere. */
type SessionRouter = {
  state: { location: { pathname: string } };
  navigate: (options: { to: typeof loginPath }) => Promise<void>;
};

/**
 * The session the signed-in pages need, kept by the page's query client, as the Waku version's `sessions.require()`:
 * a page without one goes to `/login`, at its load and whenever the server answers 401 after. `createPage` creates the
 * one instance, which the routes read from the router's context.
 */
export class Session {
  readonly #queryClient: QueryClient;

  constructor(queryClient: QueryClient) {
    this.#queryClient = queryClient;
  }

  /** The signed-in user; a redirect to `/login` without a session. */
  async require(): Promise<SessionUser> {
    try {
      return await this.#queryClient.ensureQueryData({
        ...getAuthSessionQueryOptions({ query: { staleTime: freshness } }),
        revalidateIfStale: true,
      });
    } catch (error) {
      if (isUnauthorized(error)) {
        throw redirect({ to: loginPath });
      }

      throw error;
    }
  }

  /**
   * Forgets a read of the session that failed, with the retries it may still be making, so that the next `require()`
   * asks the server again from a first try. A session that was read is kept.
   */
  forgetFailure(): void {
    this.#queryClient.removeQueries({
      queryKey: getAuthSessionQueryKey(),
      predicate: query => query.state.data === undefined,
    });
  }

  /**
   * Forgets everything the signed-in user read and changed, the session first, by a rule rather than by who observes
   * it: every read but how the server signs in, which the sign-in page shows and is no user's, and every mutation. A
   * page that reads again meanwhile gets a 401, which leads to `/login`.
   */
  forgetUser(): void {
    const signInOptions = hashKey(getAuthOptionsQueryKey());

    this.#queryClient.removeQueries({ queryKey: getAuthSessionQueryKey() });
    this.#queryClient.removeQueries({ predicate: query => query.queryHash !== signInOptions });
    this.#queryClient.getMutationCache().clear();
  }

  /**
   * Forgets the session the server refused, and goes to `/login` unless the page is there already. Once it went there,
   * it forgets the rest of what the user read too, by `forgetUser`'s rule: the next user of the tab sees none of it. A
   * page that holds unsaved work asks first, and on Stay keeps what it shows until it goes.
   */
  signedOut(router: SessionRouter): void {
    this.#queryClient.removeQueries({ queryKey: getAuthSessionQueryKey() });

    if (router.state.location.pathname !== loginPath) {
      void router.navigate({ to: loginPath }).then(() => this.forgetUser());
    }
  }
}
