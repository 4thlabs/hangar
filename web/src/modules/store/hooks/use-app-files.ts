import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import type { AppFile } from "#libs/api";
import { toastSuccess } from "#modules/common/components/toast.ts";
import { describeError } from "#modules/common/helpers/error-message.ts";
import { storeMutations, storeQueries } from "#modules/store/api/store-queries.ts";
import { composeFileName } from "#modules/store/helpers/compose-file.ts";
import { m } from "#paraglide/messages.js";

export type AppFilesOptions = {
  /** Every file of the app, as paths in its folder */
  files: string[];
  /** The file open on arrival, read with the page so the editor shows it at once */
  initialFile: AppFile;
};

/**
 * The files of the app `id`, one open at a time. Every file opened keeps its draft: moving to another file loses
 * nothing, and a file whose draft differs from what was last read or saved counts as unsaved.
 *
 * Held from before its reads come, `read` then `null`: nothing is listed, `compose.yml` is the open file, with no
 * draft, and no file is opened or created. It takes the first `read` it is given, and keeps its drafts on the next.
 */
export function useAppFiles(id: string, read: AppFilesOptions | null) {
  const queryClient = useQueryClient();
  // `null` until the first read, which nothing lists before.
  const [paths, setPaths] = useState<string[] | null>(null);
  const [selectedPath, setSelectedPath] = useState(composeFileName);
  // Maps, not objects: a file may be named `constructor` or `toString`.
  const [savedSources, setSavedSources] = useState(() => new Map<string, string>());
  const [drafts, setDrafts] = useState(() => new Map<string, string>());
  const [loadingPath, setLoadingPath] = useState<string | null>(null);
  // One message per file, shown under the editor while it is open, as compose explains itself over several lines.
  // Keyed by path, so that a read that ends once another file is open stays with its own.
  const [errors, setErrors] = useState(() => new Map<string, string | null>());
  const write = useMutation(storeMutations.writeFile());
  const create = useMutation(storeMutations.createFile());

  // Seeded once, on the first render that has the read, during that render rather than in an effect: React's
  // "adjusting some state when a prop changes", so that no render shows the read with nothing seeded. Not again, so
  // that a read again behind the editor keeps its drafts.
  if (read && paths === null) {
    const { files, initialFile } = read;

    setPaths(files);
    setSelectedPath(initialFile.path);
    setSavedSources(new Map([[initialFile.path, initialFile.source]]));
    setDrafts(new Map([[initialFile.path, initialFile.source]]));
  }

  const unsavedPaths = new Set([...drafts.keys()].filter(path => drafts.get(path) !== savedSources.get(path)));

  const setError = (path: string, message: string | null) => setErrors(current => new Map(current).set(path, message));

  /** Keeps what a file holds on disk, which its draft then starts from or is compared to. */
  const remember = (path: string, source: string) => {
    setSavedSources(current => new Map(current).set(path, source));
    setDrafts(current => new Map(current).set(path, current.get(path) ?? source));
  };

  const select = (path: string) => {
    if (paths === null) {
      return;
    }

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

  /** Keeps `source` as the draft of `path`, the file it was typed in, which may no longer be the one selected. */
  const updateDraft = (source: string, path: string) => setDrafts(current => new Map(current).set(path, source));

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
    if (paths === null) {
      return undefined;
    }

    if (paths.includes(path)) {
      select(path);

      return undefined;
    }

    try {
      await create.mutateAsync({ id, params: { path } });
    } catch (error) {
      return describeError(error);
    }

    setPaths(current => [...(current ?? []), path].sort());
    remember(path, "");
    setSelectedPath(path);
    toastSuccess(m.store_editor_file_created(), m.store_editor_file_created_description({ path }));

    return undefined;
  };

  return {
    /** Whether the first read came, which seeded the rest */
    isRead: paths !== null,
    paths: paths ?? [],
    selectedPath,
    selectedDraft: drafts.get(selectedPath),
    unsavedPaths,
    /** Why the file at `path` was refused, read or saved, under the editor while it shows that file */
    errorOf: (path: string) => errors.get(path) ?? null,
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
