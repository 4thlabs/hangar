import {
  getEditorCreateAppMutationOptions,
  getEditorCreateMutationOptions,
  getEditorFilesQueryOptions,
  getEditorReadQueryOptions,
  getEditorWriteMutationOptions,
  getEnvReadQueryKey,
  getStoreAppsQueryKey,
  getStoreAppsQueryOptions,
  getStoreInstallMutationOptions,
  getStoreNewAppQueryOptions,
  getStoreUninstallMutationOptions,
  type AppFilter,
} from "#libs/api";
import { allDockerQueries } from "#modules/common/api/docker-queries.ts";
import { editedFile } from "#modules/common/api/edited-file.ts";

/** The reads of the store and of its editor. */
export const storeQueries = {
  /** The store's apps and their counts, by the filters the server applies; all of them for none. */
  apps: (filters: readonly AppFilter[]) =>
    getStoreAppsQueryOptions(filters.length > 0 ? { filter: [...filters] } : undefined),
  /** The template of a new app's `compose.yml`, which does not change while the server runs. */
  newApp: () => getStoreNewAppQueryOptions({ query: { staleTime: Infinity } }),
  /** Every file of the app `id`, as paths in its folder: edited, read anew by the editor's loader. */
  files: (id: string) => getEditorFilesQueryOptions(id, { query: editedFile }),
  /** The file at `path` of the app `id`, as the editor opens it: edited, `compose.yml` read anew by its loader. */
  file: (id: string, path: string) => getEditorReadQueryOptions(id, { path }, { query: editedFile }),
  /**
   * The file at `path` of the app `id`, read anew from the server, never from the cache: another save may have changed
   * it. Kept no longer than `file`, whose key it shares: Query keeps the longest `gcTime` a query was given.
   */
  freshFile: (id: string, path: string) =>
    getEditorReadQueryOptions(id, { path }, { query: { staleTime: 0, gcTime: 0 } }),
};

/** The changes of the store and of its editor. */
export const storeMutations = {
  /**
   * Installs an app. The list and its counts follow, whatever the outcome, as another process may have made the change
   * meanwhile, and so does `.env.global`, which an install seeds with the variables the app references, even one that
   * fails after the seed. The Docker reads follow too, as a failure may have linked it all the same, not awaited: a
   * daemon down would hold the button through the retries of their reads.
   */
  install: () =>
    getStoreInstallMutationOptions({
      mutation: {
        onSettled: (_data, _error, _variables, _onMutateResult, { client }) => {
          void client.invalidateQueries({ queryKey: allDockerQueries });

          return Promise.all([
            client.invalidateQueries({ queryKey: getStoreAppsQueryKey() }),
            client.invalidateQueries({ queryKey: getEnvReadQueryKey() }),
          ]);
        },
      },
    }),
  /**
   * Uninstalls an app. The list and its counts follow, whatever the outcome, and so do the Docker reads, not awaited,
   * as for an install.
   */
  uninstall: () =>
    getStoreUninstallMutationOptions({
      mutation: {
        onSettled: (_data, _error, _variables, _onMutateResult, { client }) => {
          void client.invalidateQueries({ queryKey: allDockerQueries });

          return client.invalidateQueries({ queryKey: getStoreAppsQueryKey() });
        },
      },
    }),
  /** Adds a new app to the store, which lists it from then on. */
  createApp: () => getEditorCreateAppMutationOptions({ mutation: { meta: { invalidates: [getStoreAppsQueryKey()] } } }),
  /**
   * Writes a file of an app. A compose file may rename the app or change its icon, which the editor, the store and the
   * apps' pages show: the server says so, as a symlink or another case may lead to it, and the store's apps are read
   * again, the app's files under them, and the Docker reads. The drafts stay, as the editor is keyed on the app alone.
   */
  writeFile: () =>
    getEditorWriteMutationOptions({
      mutation: {
        onSuccess: ({ composeChanged }, _variables, _onMutateResult, { client }) => {
          if (composeChanged) {
            void client.invalidateQueries({ queryKey: getStoreAppsQueryKey() });
            void client.invalidateQueries({ queryKey: allDockerQueries });
          }
        },
      },
    }),
  /** Creates an empty file in an app. */
  createFile: () => getEditorCreateMutationOptions(),
};
