import {
  getAuthLoginMutationOptions,
  getAuthLogoutMutationOptions,
  getAuthOptionsQueryOptions,
  getAuthSessionQueryKey,
  getAuthSessionQueryOptions,
} from "#libs/api";

/** The reads of the sign-in and of the user's menu. */
export const authQueries = {
  /** The signed-in user, which `Session.require()` has read before any page of the frame. */
  session: () => getAuthSessionQueryOptions(),
  /** How the server signs in: whether an identity provider is configured. */
  options: () => getAuthOptionsQueryOptions(),
};

/**
 * The scope of the sign-in and the sign-out, which run one after the other: a sign-out's answer clears the session
 * cookie, so a sign-in sent before it answered would be undone by it.
 */
const sessionScope = { id: "auth.session" };

/** Signing in and out. */
export const authMutations = {
  /**
   * Signs in by password: the answer is the signed-in user, the session the frame then requires. Sent once a sign-out
   * under way has answered, pending until then.
   */
  login: () =>
    getAuthLoginMutationOptions({
      mutation: {
        scope: sessionScope,
        onSuccess: (user, _variables, _onMutateResult, { client }) =>
          client.setQueryData(getAuthSessionQueryKey(), user),
      },
    }),
  /**
   * Signs out. The menu calls it once the page is on its way to `/login`, the client emptied first: nothing read is kept
   * for the next user.
   */
  logout: () => getAuthLogoutMutationOptions({ mutation: { scope: sessionScope } }),
};
