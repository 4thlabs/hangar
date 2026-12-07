import { noop, QueryObserver, type QueryClient, type QueryExecuteOptions, type QueryKey } from "@tanstack/react-query";

type PageReadOptions = {
  /**
   * Read anew, never from the cache, as an edited file is: any copy the cache still holds is dropped first, so that a
   * read that fails shows its failure, never that copy. Not read when its page already shows it, as the loader runs
   * again behind it (`router.invalidate()`): its form, and what is typed in it, stay.
   */
  fresh?: boolean;
};

/**
 * A read a route's loader waits for, so that the router keeps the page it leaves until the new one comes whole, as
 * TanStack Router's guide to Query has it. A copy in the cache is taken at once (`staleTime: "static"`): the card's own
 * `useQuery` reads it again behind the page, as its `staleTime` says. Tried once: a server that answers 502 holds the
 * old page for that try alone, and the card's `useQuery` makes the retries. It never fails, nor fails the route: a read
 * that failed is shown by its card, with its Retry.
 */
export async function pageRead<TQueryFnData, TError, TData, TQueryKey extends QueryKey>(
  queryClient: QueryClient,
  options: QueryExecuteOptions<TQueryFnData, TError, TData, TQueryFnData, TQueryKey>,
  { fresh = false }: PageReadOptions = {},
): Promise<void> {
  if (fresh) {
    if (queryClient.getQueryCache().find({ queryKey: options.queryKey, exact: true })?.isActive()) {
      return;
    }

    await queryClient.resetQueries({ queryKey: options.queryKey, exact: true });
  }

  await queryClient.query({ ...options, staleTime: fresh ? 0 : "static", retry: false }).catch(noop);
}

/**
 * Waits for a loader's `reads`, the edited files of `files` kept in the cache until all of them settle, so that the
 * page mounts on what its loader read of them. `editedFile`'s `gcTime` of 0 drops a read that nothing observes as soon
 * as it ends, and the page mounts only once every read it awaits is in. Each is held by an observer from before its
 * read, which Query never collects a read under: disabled, it reads nothing, and leaves the read inactive, as it was.
 * Its own `gcTime` of 0 leaves the read's, as Query keeps the longest. Settled, the reads are let go, failed or not.
 */
export async function keptUntilRead(
  queryClient: QueryClient,
  files: readonly QueryKey[],
  reads: () => Promise<unknown>,
): Promise<void> {
  const releases = files.map(queryKey =>
    new QueryObserver(queryClient, { queryKey, enabled: false, gcTime: 0 }).subscribe(noop),
  );

  try {
    await reads();
  } finally {
    for (const release of releases) {
      release();
    }
  }
}
