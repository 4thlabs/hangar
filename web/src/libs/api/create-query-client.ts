import { MutationCache, QueryCache, QueryClient, type QueryKey } from "@tanstack/react-query";
import { ApiError } from "./api-fetch.ts";
import type { ShownCardInput } from "./generated.ts";

declare module "@tanstack/react-query" {
  interface Register {
    /** What a query's options say of it to the page. */
    queryMeta: {
      /**
       * The card this read is of, as the page's follow stream names it: followed while the read is active, so that the
       * server keeps it loaded and tells when to read it again (`POST /api/follow`).
       */
      followed?: ShownCardInput;
    };
    /** What a mutation's options say of it to the client (ADR 0002, decision 2). */
    mutationMeta: {
      /**
       * The reads a success makes stale, each a key or the prefix of a whole area (`["api", "docker"]`): the client
       * reads them again, and the mutation stays pending until they are done. Never on a failure: "read again whatever
       * the outcome" is the mutation's own `onSettled`.
       */
      invalidates?: readonly QueryKey[];
      /**
       * Whether it signs the user out: its 401 says the session was gone already, which is what it asked, so the
       * client does not take it for a session lost and leaves the caller to go on.
       */
      signsOut?: boolean;
    };
  }
}

/** How many times a query that failed on the server's side is asked again. */
const retries = 3;

/**
 * The page's query client, which calls `onUnauthorized` whenever the server answers a query or a mutation with a 401:
 * the session has expired, or its user is no longer in `hangar.yml`; but a sign-out's, `meta.signsOut`. A mutation that succeeds has the reads its
 * `meta.invalidates` names read again, and stays pending until they are.
 */
export function createQueryClient(onUnauthorized: () => void = () => {}): QueryClient {
  const onError = (error: Error) => {
    if (isUnauthorized(error)) {
      onUnauthorized();
    }
  };

  return new QueryClient({
    queryCache: new QueryCache({ onError }),
    mutationCache: new MutationCache({
      onError: (error, _variables, _onMutateResult, mutation) => {
        if (!mutation.meta?.signsOut) {
          onError(error);
        }
      },
      // Awaited by the mutation, before its own `onSuccess`: a form keyed by its read opens on what was saved.
      onSuccess: async (_data, _variables, _onMutateResult, mutation, { client }) => {
        const stale = mutation.meta?.invalidates ?? [];

        await Promise.all(stale.map(queryKey => client.invalidateQueries({ queryKey })));
      },
    }),
    defaultOptions: {
      queries: {
        retry: shouldRetry,
        // A read is fresh for 15 seconds, the maintainer's decision (#261): a read a route's loader prefetched is not
        // made again as its component mounts, nor by the click that follows a hover, which runs the loader again, and a
        // page seen again within 15 seconds is not read again (ADR 0002, rule 15). A mutation's `meta.invalidates` and
        // the follow stream's changes still make their reads stale at once, and a poll's `refetchInterval`, as a stack's
        // tasks', reads again whatever the `staleTime`.
        staleTime: 15_000,
        // A read stays in the tab until the page is reloaded, the maintainer's decision (#255): a page seen once shows
        // its last data at once, never its loader again, and reads again behind it as its `staleTime` says. Query's
        // default dropped a read 5 minutes after its last observer left.
        gcTime: Infinity,
      },
    },
  });
}

/** Whether `error` is the server's 401. */
export function isUnauthorized(error: unknown): boolean {
  return error instanceof ApiError && error.status === 401;
}

/** An error below 500 answers the same when asked again: a missing app, a refused session. */
function shouldRetry(failures: number, error: Error): boolean {
  if (error instanceof ApiError && error.status < 500) {
    return false;
  }

  return failures < retries;
}
