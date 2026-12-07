import type { EditorView } from "@codemirror/view";
import { cn } from "cn";
import { SaveIcon } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { CodeEditorBox } from "#modules/common/components/code-editor-box.tsx";
import { PendingButton } from "#modules/common/components/pending-button.tsx";
import { usePendingDelay } from "#modules/common/hooks/use-pending-delay.ts";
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

/**
 * The file shown while the next is read: dimmed past the router's delay, as any wait inside a page shows its still bar,
 * so that a fast read changes nothing on screen. In CSS alone, a transition of its opacity alone, as a transform would
 * move CodeMirror's fixed tooltips, its delay the router's (`usePendingDelay`); over the theme's
 * `--animation-duration-fade`, as `Pending`'s bar, and under `prefers-reduced-motion` only its duration goes to 0. Not
 * behind a failed read's box, where it would run unseen, and the file shown next come back dimmed.
 */
const dimmedPastDelay = "opacity-50 transition-opacity duration-(--animation-duration-fade) motion-reduce:duration-0";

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
 * It opens with its files and its `compose.yml`, which the route's loader awaits. When those reads failed in the
 * loader, the page reads them again as it mounts, and its frame is one tree meanwhile: the tree's list and the
 * editor's box are a `Pending` of their size, and Save is disabled, until the first read seeds its files. So the tree,
 * its toggle on a phone, the box and Save keep their nodes, and their state, as the reads and the editor come.
 *
 * It keeps one CodeMirror view from its first file on, each file its own document in it, with its cursor, its scroll and
 * its undo history. The file shown stays until the next one is read: inert, with Save disabled and its path above it,
 * dimmed past the router's delay. A file whose read failed hides the view, kept, behind its empty box and its error.
 *
 * It edits the app it first read: the route keys it on the app, as moving to another app's editor keeps the page
 * mounted.
 */
export function AppEditor({ id, read, aside, serviceMarks, serviceLinks }: AppEditorProps) {
  const files = useAppFiles(id, read);
  const viewRef = useRef<EditorView | null>(null);
  // The file the editor shows: the one selected once its draft is there, the one shown before until then, as a
  // navigation keeps the page it leaves until the next one is ready. React's "storing information from previous
  // renders", in the render that brings the draft, so that no commit shows the new path over the old text.
  const [shownPath, setShownPath] = useState(files.selectedPath);

  if (files.selectedDraft !== undefined && shownPath !== files.selectedPath) {
    setShownPath(files.selectedPath);
  }

  const isWaiting = shownPath !== files.selectedPath;
  const hasFailed = files.isRead && !files.isLoading && files.selectedDraft === undefined;
  const isDimmed = isWaiting && !hasFailed;
  const delay = usePendingDelay();
  const isComposeShown = shownPath === composeFileName;
  // What the page says is on screen, its path and its refusal: the empty box of a file whose read failed, else the file
  // the view shows.
  const pathOnScreen = hasFailed ? files.selectedPath : shownPath;
  const error = files.errorOf(pathOnScreen);
  // The last request shown: a request is shown once, and a new object is a new request.
  const shownReveal = useRef<{ service: string } | null>(null);
  const { revealed, onMarkSelect } = serviceLinks;

  // A new request opens `compose.yml`, then shows the service once the view shows it, a render later from another
  // file. On every render, as what it waits for, the view, is no state.
  useEffect(() => {
    if (!revealed || revealed === shownReveal.current) {
      return;
    }

    if (files.selectedPath !== composeFileName) {
      files.select(composeFileName);

      return;
    }

    if (isComposeShown && viewRef.current) {
      revealService(viewRef.current, revealed.service);
      shownReveal.current = revealed;
    }
  });

  // On each new read and each frame of the stats, and as the view shows `compose.yml` again; a mark whose text did not
  // change is not redrawn. Its document starts from the marks of its first opening, which its extension holds. Before
  // the paint, after the view's own layout effect has swapped `compose.yml` in, so that no frame shows its old marks.
  useLayoutEffect(() => {
    if (isComposeShown) {
      viewRef.current?.dispatch({ effects: setServiceMarks.of({ marks: serviceMarks, onSelect: onMarkSelect }) });
    }
  }, [serviceMarks, onMarkSelect, isComposeShown]);

  // One grid, its places explicit: the tree first, then what the page puts under it, then the open file, which joins
  // them as a second column from `md` up.
  return (
    <div className="grid gap-3 md:grid-cols-[minmax(12rem,16rem)_1fr] md:grid-rows-[auto_1fr]">
      <div className="row-start-1 min-w-0 md:col-start-1">
        <AppFileTree files={files.isRead ? files : null} />
      </div>
      <div className="row-start-3 flex min-w-0 flex-col gap-3 md:col-start-2 md:row-span-2 md:row-start-1">
        <p className="font-mono text-sm text-muted-foreground">{pathOnScreen}</p>
        {/* Inert, the view is out of the accessibility tree: a screen reader still hears that the next file is read.
            Always there, empty but during a read, as a live region tells what changes in it, not what mounts with it. */}
        <p role="status" className="sr-only">
          {isWaiting && !hasFailed ? m.store_editor_reading_file({ path: files.selectedPath }) : ""}
        </p>
        <div className="relative">
          <div
            inert={isWaiting}
            className={cn(hasFailed ? "invisible" : isDimmed && dimmedPastDelay)}
            style={isDimmed ? { transitionDelay: delay } : undefined}
          >
            <CodeEditorBox
              documentKey={shownPath}
              // The box until the first file is read. While the next file is read, the view keeps the document it shows,
              // whatever this text.
              defaultValue={isWaiting ? "" : files.selectedDraft}
              label={m.store_editor_reading_file({ path: files.selectedPath })}
              // Each change to the file it was made in, the one the view shows, even one that lands while the next is read.
              onChange={files.updateDraft}
              className={editorBox}
              // Read as each file is first opened: compose's marks of that moment, then each set by the effect above.
              extensions={
                isComposeShown ? [serviceMarksExtension({ marks: serviceMarks, onSelect: onMarkSelect })] : []
              }
              viewRef={viewRef}
            />
          </div>
          {hasFailed && (
            // A file whose read failed, which its error under it says why: an empty box over the view, kept, unseen
            // rather than out of the layout, as a browser resets the scroll of an element under `display: none`.
            <div className="absolute inset-0 rounded-lg border border-input" />
          )}
        </div>
        {error && (
          <pre role="alert" className="text-sm whitespace-pre-wrap text-destructive">
            {error}
          </pre>
        )}
        <PendingButton
          type="button"
          className="self-start"
          pending={files.isPending}
          pendingLabel={m.store_editor_validating()}
          icon={<SaveIcon data-icon="inline-start" />}
          // Not until the file selected is read: the view shows the one before until then.
          disabled={files.selectedDraft === undefined}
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
