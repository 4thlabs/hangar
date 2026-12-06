import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import type { AppFile } from "#libs/api";
import { toastSuccess } from "#modules/common/components/toast.ts";
import { describeError } from "#modules/common/helpers/error-message.ts";
import { storeMutations, storeQueries } from "#modules/store/api/store-queries.ts";
import { m } from "#paraglide/messages.js";

export type AppFilesOptions = {
  id: string;
  /** Every file of the app, as paths in its folder */
  files: string[];
  /** The file open on arrival, read with the page so the editor shows it at once */
  initialFile: AppFile;
};

/**
 * The files of an app, one open at a time. Every file opened keeps its draft: moving to another file loses nothing,
 * and a file whose draft differs from what was last read or saved counts as unsaved.
 */
export function useAppFiles({ id, files, initialFile }: AppFilesOptions) {
  const queryClient = useQueryClient();
  const [paths, setPaths] = useState(files);
  const [selectedPath, setSelectedPath] = useState(initialFile.path);
  // Maps, not objects: a file may be named `constructor` or `toString`.
  const [savedSources, setSavedSources] = useState(() => new Map([[initialFile.path, initialFile.source]]));
  const [drafts, setDrafts] = useState(() => new Map([[initialFile.path, initialFile.source]]));
  const [loadingPath, setLoadingPath] = useState<string | null>(null);
  // One message per file, shown under the editor while it is open, as compose explains itself over several lines.
  // Keyed by path, so that a read that ends once another file is open stays with its own.
  const [errors, setErrors] = useState(() => new Map<string, string | null>());
  const write = useMutation(storeMutations.writeFile());
  const create = useMutation(storeMutations.createFile());

  const unsavedPaths = new Set([...drafts.keys()].filter(path => drafts.get(path) !== savedSources.get(path)));

  const setError = (path: string, message: string | null) => setErrors(current => new Map(current).set(path, message));

  /** Keeps what a file holds on disk, which its draft then starts from or is compared to. */
  const remember = (path: string, source: string) => {
    setSavedSources(current => new Map(current).set(path, source));
    setDrafts(current => new Map(current).set(path, current.get(path) ?? source));
  };

  const select = (path: string) => {
    setSelectedPath(path);

    if (drafts.has(path)) {
      return;
    }

    setError(path, null);
    setLoadingPath(path);
    // Read anew, never from a cache: another save, or a sync, may have changed it.
    queryClient
      .fetchQuery(storeQueries.freshFile(id, path))
      .then(file => remember(path, file.source))
      .catch((error: unknown) => setError(path, describeError(error)))
      .finally(() => setLoadingPath(current => (current === path ? null : current)));
  };

  const updateDraft = (source: string) => setDrafts(current => new Map(current).set(selectedPath, source));

  const save = () => {
    const path = selectedPath;
    const source = drafts.get(path);

    if (source === undefined) {
      return;
    }

    write.mutate(
      { id, params: { path }, data: { source } },
      {
        onSuccess: () => {
          setError(path, null);
          setSavedSources(current => new Map(current).set(path, source));
          toastSuccess(m.store_editor_file_saved(), m.store_editor_file_saved_description({ path }));
        },
        // Under the editor of the file saved, which the core's refusal always names, not in a toast: a form's refusal.
        onError: error => setError(path, describeError(error)),
      },
    );
  };

  /**
   * Creates an empty file, then opens it; one listed already is opened, and the server refuses any other path taken.
   * Resolves to why it was refused, which the new file's input shows, or to `undefined` once the file is there.
   */
  const createFile = async (path: string): Promise<string | undefined> => {
    if (paths.includes(path)) {
      select(path);

      return undefined;
    }

    try {
      await create.mutateAsync({ id, params: { path } });
    } catch (error) {
      return describeError(error);
    }

    setPaths(current => [...current, path].sort());
    remember(path, "");
    setSelectedPath(path);
    toastSuccess(m.store_editor_file_created(), m.store_editor_file_created_description({ path }));

    return undefined;
  };

  return {
    paths,
    selectedPath,
    selectedDraft: drafts.get(selectedPath),
    unsavedPaths,
    error: errors.get(selectedPath) ?? null,
    isLoading: loadingPath === selectedPath,
    isPending: write.isPending || create.isPending,
    select,
    updateDraft,
    save,
    create: createFile,
  };
}

/** The files of an app as the editor holds them, and what it does with them. */
export type AppFiles = ReturnType<typeof useAppFiles>;
