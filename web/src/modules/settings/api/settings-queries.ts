import type { QueryClient, QueryKey } from "@tanstack/react-query";
import {
  getConfigReadQueryKey,
  getConfigReadQueryOptions,
  getConfigSaveMutationOptions,
  getEnvReadQueryKey,
  getEnvReadQueryOptions,
  getEnvSaveMutationOptions,
  getJobsCancelMutationOptions,
  getJobsListQueryKey,
  getJobsListQueryOptions,
  getJobsRunMutationOptions,
  getSelfUpdateStartMutationOptions,
  getSelfUpdateStatusQueryKey,
  getSelfUpdateStatusQueryOptions,
  getStoreAppsQueryKey,
  getStoreStatusQueryKey,
  getStoreStatusQueryOptions,
  getStoreSyncMutationOptions,
  type GlobalVariables,
  type StoreStatus,
} from "#libs/api";
import { allDockerQueries } from "#modules/common/api/docker-queries.ts";
import { editedFile } from "#modules/common/api/edited-file.ts";
import { jobsPollDelay } from "#modules/settings/helpers/job-text.ts";
import { syncPollMs } from "#modules/settings/helpers/store-sync.ts";
import { hangarPollMs, isSelfUpdateView } from "#modules/settings/helpers/wait-for-hangar.ts";

/** The reads of the settings' cards. */
export const settingsQueries = {
  /** `.env.global`, edited: read anew by the page's loader. */
  env: () => getEnvReadQueryOptions({ query: editedFile }),
  /** `hangar.yml`, edited: read anew by the page's loader. */
  config: () => getConfigReadQueryOptions({ query: editedFile }),
  /**
   * The store's URL, whether it is cloned, and its sync: read again each second while a sync runs. Awaited by the page's
   * loader.
   */
  storeStatus: () =>
    getStoreStatusQueryOptions({
      query: {
        refetchInterval: query => (query.state.data?.sync?.state === "running" ? syncPollMs : false),
      },
    }),
  /**
   * The runs of the server's jobs: read again each second while one waits or runs, and every 30 seconds otherwise.
   * Awaited by the page's loader.
   */
  jobs: () =>
    getJobsListQueryOptions({
      query: { refetchInterval: query => jobsPollDelay(query.state.data ?? []) },
    }),
  /**
   * The image Hangar's update of itself pulls, or why it cannot update itself where it runs. Awaited by the page's
   * loader. Read again every 2 seconds while an update runs, until it does not: the page a reload loads may read it while
   * the relay that created its server still exits.
   */
  selfUpdate: () =>
    getSelfUpdateStatusQueryOptions({
      query: {
        refetchInterval: query =>
          query.state.data?.state === "unavailable" && query.state.data.reason === "in_progress" ? hangarPollMs : false,
      },
    }),
};

/**
 * What a sync that ended may have changed: the apps it linked, which the Docker pages list, the hangar.yml it brought,
 * the .env.global it seeded.
 */
export const staleAfterSync: readonly QueryKey[] = [
  getStoreAppsQueryKey(),
  allDockerQueries,
  getConfigReadQueryKey(),
  getEnvReadQueryKey(),
];

/** The changes of the settings' cards. */
export const settingsMutations = {
  /**
   * Saves `.env.global`: the answer is the file as written, which the card starts again from. Written over the read the
   * cache holds, which it keeps until a reload, the card left or not; never as an entry of its own, as when an opening
   * of the page dropped the read meanwhile to read the file anew, which that read then shows.
   */
  saveEnv: () =>
    getEnvSaveMutationOptions({
      mutation: {
        onSuccess: (written, _variables, _onMutateResult, { client }) =>
          client.setQueryData(getEnvReadQueryKey(), (read: GlobalVariables | undefined) => read && written),
      },
    }),
  /**
   * Saves `hangar.yml`: the file as written, and the apps it links, are read again, and the save stays pending until
   * they are, so that the editor, which takes no typing meanwhile, opens on what was saved. The Docker pages, which
   * list the apps it links in their categories, are read again too, not awaited: a daemon down would hold the save
   * through the retries of their reads.
   */
  saveConfig: () =>
    getConfigSaveMutationOptions({
      mutation: {
        meta: { invalidates: [getConfigReadQueryKey(), getStoreAppsQueryKey()] },
        onSuccess: (_data, _variables, _onMutateResult, { client }) =>
          void client.invalidateQueries({ queryKey: allDockerQueries }),
      },
    }),
  /** Starts a sync of the store: the answer is the sync as it starts, which the status holds from then on. */
  syncStore: () =>
    getStoreSyncMutationOptions({
      mutation: {
        onSuccess: (started, _variables, _onMutateResult, { client }) =>
          client.setQueryData(getStoreStatusQueryKey(), (previous: StoreStatus | undefined) =>
            previous ? { ...previous, sync: started } : previous,
          ),
      },
    }),
  /** Asks for a run again; the runs are read again whatever the outcome, as a run refused has changed since. */
  runJob: () =>
    getJobsRunMutationOptions({
      mutation: { onSettled: (_data, _error, _variables, _onMutateResult, { client }) => readJobsAgain(client) },
    }),
  /** Cancels a run; the runs are read again whatever the outcome, as a run that ended has changed since. */
  cancelJob: () =>
    getJobsCancelMutationOptions({
      mutation: { onSettled: (_data, _error, _variables, _onMutateResult, { client }) => readJobsAgain(client) },
    }),
  /**
   * Starts Hangar's update of itself; whether it can is read again whatever the outcome: one started runs, one refused
   * says why.
   */
  startSelfUpdate: () =>
    getSelfUpdateStartMutationOptions({
      mutation: {
        onSettled: (_data, _error, _variables, _onMutateResult, { client }) =>
          client.invalidateQueries({ queryKey: getSelfUpdateStatusQueryKey() }),
      },
    }),
};

/**
 * The key of the update's state as the wait reads it, apart from the card's: a read of it that fails is no failure of
 * the card, and it never joins the card's own read, which retries a 5xx for seconds.
 */
const selfUpdateWaitKey = [...getSelfUpdateStatusQueryKey(), "wait"] as const;

/**
 * The answer of `GET /self-update`, read anew, once, for the wait of an update, which reads it again 2 seconds later
 * rather than retrying it; cancelled once `signal` aborts. It goes through the cache, under a key of its own, so that a
 * 401 goes to the sign-in page as any read's does. The card shows what it read when it is a view, never its failure.
 * It is the JSON as it came, which the wait checks: a proxy, or a server of another version, may answer it.
 */
export async function readSelfUpdate(client: QueryClient, signal: AbortSignal): Promise<unknown> {
  const cancel = () => void client.cancelQueries({ queryKey: selfUpdateWaitKey, exact: true });

  signal.throwIfAborted();
  signal.addEventListener("abort", cancel, { once: true });

  try {
    const answer: unknown = await client.fetchQuery(
      getSelfUpdateStatusQueryOptions({
        query: { queryKey: selfUpdateWaitKey, staleTime: 0, gcTime: 0, retry: false },
      }),
    );

    if (isSelfUpdateView(answer)) {
      client.setQueryData(getSelfUpdateStatusQueryKey(), answer);
    }

    return answer;
  } finally {
    signal.removeEventListener("abort", cancel);
  }
}

/** Reads the runs of the jobs again. */
function readJobsAgain(client: QueryClient): Promise<void> {
  return client.invalidateQueries({ queryKey: getJobsListQueryKey() });
}
