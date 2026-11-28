import type { EditorView } from "@codemirror/view";
import { SaveIcon } from "lucide-react";
import { lazy, Suspense, useEffect, useRef, type ReactNode } from "react";
import { PendingButton } from "#modules/common/components/pending-button.tsx";
import { Spinner } from "#modules/common/ui/spinner.tsx";
import { AppFileTree } from "#modules/store/components/app-file-tree.tsx";
import { UnsavedFilesGuard } from "#modules/store/components/unsaved-files-guard.tsx";
import { composeFileName } from "#modules/store/helpers/compose-file.ts";
import {
  revealService,
  serviceMarksExtension,
  setServiceMarks,
  type ServiceMarks,
} from "#modules/store/helpers/compose-marks.ts";
import { useAppFiles, type AppFilesOptions } from "#modules/store/hooks/use-app-files.ts";
import { m } from "#paraglide/messages.js";

/** CodeMirror, loaded with the first page that edits a file rather than with every page. */
const CodeEditor = lazy(async () => ({ default: (await import("#modules/common/ui/code-editor.tsx")).CodeEditor }));

/** What links the services of `compose.yml` to what the page shows of them beside the editor. */
export type ServiceLinks = {
  /**
   * The service to show in `compose.yml`, opened for it: each new object shows it again, as a second click on the
   * same service does
   */
  revealed: { service: string } | null;
  /** What a click on a service's mark does */
  onMarkSelect: (service: string) => void;
};

type AppEditorProps = AppFilesOptions & {
  /** What the page shows under the file tree, as the app's services */
  aside: ReactNode;
  /** What each service's line of `compose.yml` ends with, `null` while there is nothing to tell */
  serviceMarks: ServiceMarks | null;
  serviceLinks: ServiceLinks;
};

/**
 * Edits every file of a store app: the file tree and what the page puts under it on the left, the open file beside
 * them, and why a file was refused under it. In `compose.yml`, each service's line ends with its mark. Leaving it
 * with a file unsaved asks first.
 *
 * Keyed on the app: moving to another app's editor keeps the page mounted, as only its `$id` changes, and the tree,
 * the open file and the drafts were seeded by the app the editor opened on.
 */
export function AppEditor(props: AppEditorProps) {
  return <SingleAppEditor key={props.id} {...props} />;
}

/** The editor of the one app it mounted with. */
function SingleAppEditor({ aside, serviceMarks, serviceLinks, ...options }: AppEditorProps) {
  const files = useAppFiles(options);
  const viewRef = useRef<EditorView | null>(null);
  const isComposeOpen = files.selectedPath === composeFileName;
  // The last request shown: a request is shown once, and a new object is a new request.
  const shownReveal = useRef<{ service: string } | null>(null);
  const { revealed, onMarkSelect } = serviceLinks;

  // A new request opens `compose.yml`, then shows the service once its editor is there, a render later from another
  // file. On every render, as what it waits for, the view, is no state.
  useEffect(() => {
    if (!revealed || revealed === shownReveal.current) {
      return;
    }

    if (!isComposeOpen) {
      files.select(composeFileName);

      return;
    }

    if (viewRef.current) {
      revealService(viewRef.current, revealed.service);
      shownReveal.current = revealed;
    }
  });

  // On each new read and each frame of the stats; a mark whose text did not change is not redrawn. A compose file
  // opened since starts from the marks of its mount, which its extension holds.
  useEffect(() => {
    if (isComposeOpen) {
      viewRef.current?.dispatch({ effects: setServiceMarks.of({ marks: serviceMarks, onSelect: onMarkSelect }) });
    }
  }, [serviceMarks, onMarkSelect, isComposeOpen]);

  return (
    <div className="grid gap-3 md:grid-cols-[minmax(12rem,16rem)_1fr]">
      <div className="flex min-w-0 flex-col gap-3">
        <AppFileTree
          paths={files.paths}
          selectedPath={files.selectedPath}
          unsavedPaths={files.unsavedPaths}
          onSelect={files.select}
          onCreate={files.create}
          isCreating={files.isPending}
        />
        {aside}
      </div>
      <div className="flex min-w-0 flex-col gap-3">
        <p className="font-mono text-sm text-muted-foreground">{files.selectedPath}</p>
        {files.selectedDraft === undefined ? (
          <div className="flex h-[65vh] items-center justify-center rounded-lg border border-input">
            {files.isLoading && <Spinner />}
          </div>
        ) : (
          <Suspense fallback={<Spinner />}>
            <CodeEditor
              key={files.selectedPath}
              defaultValue={files.selectedDraft}
              onChange={files.updateDraft}
              className="h-[65vh]"
              // Read once, as the editor mounts: the marks of that moment, then each set by the effect above.
              extensions={isComposeOpen ? [serviceMarksExtension({ marks: serviceMarks, onSelect: onMarkSelect })] : []}
              viewRef={viewRef}
            />
          </Suspense>
        )}
        {files.error && (
          <pre role="alert" className="text-sm whitespace-pre-wrap text-destructive">
            {files.error}
          </pre>
        )}
        <PendingButton
          type="button"
          className="self-start"
          pending={files.isPending}
          pendingLabel={m.store_editor_validating()}
          icon={<SaveIcon data-icon="inline-start" />}
          disabled={files.selectedDraft === undefined}
          onClick={files.save}
        >
          {m.store_editor_save()}
        </PendingButton>
      </div>
      <UnsavedFilesGuard paths={files.unsavedPaths} />
    </div>
  );
}
