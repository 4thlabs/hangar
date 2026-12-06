import type { EditorView } from "@codemirror/view";
import { SaveIcon } from "lucide-react";
import { useEffect, useRef, type ReactNode } from "react";
import { EditorPending, LazyCodeEditor } from "#modules/common/components/lazy-code-editor.tsx";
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
import { useAppFiles, type AppFiles, type AppFilesOptions } from "#modules/store/hooks/use-app-files.ts";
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
 * Its frame shows at once, before its reads come: the tree's list and the editor's box are then a `Pending` of their
 * size, and Save is disabled. The editor itself, which its reads seed, mounts once they are there, in the same grid
 * and with the same pieces, so that nothing moves; what the page puts under the tree stays mounted throughout.
 *
 * Keyed on the app: moving to another app's editor keeps the page mounted, as only its `$id` changes, and the tree,
 * the open file and the drafts were seeded by the app the editor opened on.
 */
export function AppEditor({ read, aside, ...props }: AppEditorProps) {
  // One grid, its places explicit: the tree first, then what the page puts under it, then the open file, which joins
  // them as a second column from `md` up.
  return (
    <div className="grid gap-3 md:grid-cols-[minmax(12rem,16rem)_1fr] md:grid-rows-[auto_1fr]">
      {read ? (
        <SingleAppEditor key={read.id} read={read} {...props} />
      ) : (
        <EditorPlaces files={null}>
          <EditorPending className={editorBox} label={m.store_editor_reading_file({ path: composeFileName })} />
        </EditorPlaces>
      )}
      <div className="row-start-2 min-w-0 md:col-start-1 md:self-start">{aside}</div>
    </div>
  );
}

/** The editor of the one app it mounted with. */
function SingleAppEditor({
  read,
  serviceMarks,
  serviceLinks,
}: Omit<AppEditorProps, "aside"> & { read: AppFilesOptions }) {
  const files = useAppFiles(read);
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
    <>
      <EditorPlaces files={files}>
        {files.selectedDraft === undefined ? (
          files.isLoading ? (
            <EditorPending className={editorBox} label={m.store_editor_reading_file({ path: files.selectedPath })} />
          ) : (
            <div className={`${editorBox} rounded-lg border border-input`} />
          )
        ) : (
          <LazyCodeEditor
            key={files.selectedPath}
            defaultValue={files.selectedDraft}
            onChange={files.updateDraft}
            className={editorBox}
            // Read once, as the editor mounts: the marks of that moment, then each set by the effect above.
            extensions={isComposeOpen ? [serviceMarksExtension({ marks: serviceMarks, onSelect: onMarkSelect })] : []}
            viewRef={viewRef}
          />
        )}
      </EditorPlaces>
      <UnsavedFilesGuard paths={files.unsavedPaths} />
    </>
  );
}

type EditorPlacesProps = {
  /** The app's files as the editor holds them, `null` while they are read */
  files: AppFiles | null;
  /** The open file's place: its editor, or what it waits for */
  children: ReactNode;
};

/**
 * The tree, and the open file's column: its path, its place, why it was refused and Save. The same pieces while the
 * reads wait and once they came, placed in `AppEditor`'s grid.
 */
function EditorPlaces({ files, children }: EditorPlacesProps) {
  return (
    <>
      <div className="row-start-1 min-w-0 md:col-start-1">
        <AppFileTree files={files} />
      </div>
      <div className="row-start-3 flex min-w-0 flex-col gap-3 md:col-start-2 md:row-span-2 md:row-start-1">
        <p className="font-mono text-sm text-muted-foreground">{files?.selectedPath ?? composeFileName}</p>
        {children}
        {files?.error && (
          <pre role="alert" className="text-sm whitespace-pre-wrap text-destructive">
            {files.error}
          </pre>
        )}
        <PendingButton
          type="button"
          className="self-start"
          pending={files?.isPending ?? false}
          pendingLabel={m.store_editor_validating()}
          icon={<SaveIcon data-icon="inline-start" />}
          disabled={files?.selectedDraft === undefined}
          onClick={files?.save}
        >
          {m.store_editor_save()}
        </PendingButton>
      </div>
    </>
  );
}
