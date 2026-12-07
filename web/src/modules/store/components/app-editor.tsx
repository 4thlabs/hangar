import type { EditorView } from "@codemirror/view";
import { SaveIcon } from "lucide-react";
import { useDeferredValue, useEffect, useRef, type ReactNode } from "react";
import { CodeEditorBox } from "#modules/common/components/code-editor-box.tsx";
import { PendingButton } from "#modules/common/components/pending-button.tsx";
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

/** The size of the editor's box, the same whether it shows a file or waits for one. */
const editorBox = "h-[65vh]";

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

type AppEditorProps = {
  /** The app whose files it edits */
  id: string;
  /** The app's files and the file it opens on, `null` while they are read: its frame shows, each wait a `Pending` */
  read: AppFilesOptions | null;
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
 * Its frame shows at once, before its reads come, and is one tree from then on: the tree's list and the editor's box
 * are a `Pending` of their size, and Save is disabled, until the first read seeds its files. So the tree, its toggle on
 * a phone, the box and Save keep their nodes, and their state, as the reads and the editor come.
 *
 * It edits the app it first read: the route keys it on the app, as moving to another app's editor keeps the page
 * mounted.
 */
export function AppEditor({ id, read, aside, serviceMarks, serviceLinks }: AppEditorProps) {
  const files = useAppFiles(id, read);
  const viewRef = useRef<EditorView | null>(null);
  const isComposeOpen = files.selectedPath === composeFileName;
  // The last request shown: a request is shown once, and a new object is a new request.
  const shownReveal = useRef<{ service: string } | null>(null);
  const { revealed, onMarkSelect } = serviceLinks;
  // The switch from the box's wait to the editor, deferred: the editor mounts in a render of its own, after the urgent
  // one that brought the file, and builds CodeMirror's view in its effect after that commit; Save waits for the
  // switch. CodeMirror's code is in the route's chunk, so nothing suspends.
  const isEditorShown = useDeferredValue(files.selectedDraft !== undefined);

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

  // One grid, its places explicit: the tree first, then what the page puts under it, then the open file, which joins
  // them as a second column from `md` up.
  return (
    <div className="grid gap-3 md:grid-cols-[minmax(12rem,16rem)_1fr] md:grid-rows-[auto_1fr]">
      <div className="row-start-1 min-w-0 md:col-start-1">
        <AppFileTree files={files.isRead ? files : null} />
      </div>
      <div className="row-start-3 flex min-w-0 flex-col gap-3 md:col-start-2 md:row-span-2 md:row-start-1">
        <p className="font-mono text-sm text-muted-foreground">{files.selectedPath}</p>
        {files.isRead && !files.isLoading && files.selectedDraft === undefined ? (
          // A file whose read failed, which its error under it says why.
          <div className={`${editorBox} rounded-lg border border-input`} />
        ) : (
          // Another file is another wait: a box of its own.
          <CodeEditorBox
            key={files.selectedPath}
            defaultValue={isEditorShown ? files.selectedDraft : undefined}
            label={m.store_editor_reading_file({ path: files.selectedPath })}
            // A part of the editor, a page made only of parts: its wait keeps the page's delay (#351).
            page
            onChange={files.updateDraft}
            className={editorBox}
            // Read once, as the editor mounts: the marks of that moment, then each set by the effect above.
            extensions={isComposeOpen ? [serviceMarksExtension({ marks: serviceMarks, onSelect: onMarkSelect })] : []}
            viewRef={viewRef}
          />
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
          // Not before the editor shows the file: the box may still wait for its deferred switch.
          disabled={!isEditorShown || files.selectedDraft === undefined}
          onClick={files.save}
        >
          {m.store_editor_save()}
        </PendingButton>
      </div>
      <div className="row-start-2 min-w-0 md:col-start-1 md:self-start">{aside}</div>
      <UnsavedFilesGuard paths={files.unsavedPaths} />
    </div>
  );
}
