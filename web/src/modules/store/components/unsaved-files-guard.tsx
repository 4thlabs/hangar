import { useBlocker } from "@tanstack/react-router";
import { ConfirmDialog } from "#modules/common/components/confirm-dialog.tsx";
import { unsavedPathsText } from "#modules/store/helpers/unsaved-paths.ts";
import { m } from "#paraglide/messages.js";

/**
 * Asks before the page leaves an editor whose files are not all saved, naming them: Stay keeps the drafts, Discard
 * and leave goes. A reload or a closed tab asks too, in the browser's own words. Nothing is asked while every file is
 * saved, nor for a navigation that stays on the same editor.
 */
export function UnsavedFilesGuard({ paths }: { paths: ReadonlySet<string> }) {
  // Registered only while a file is unsaved: the router's `beforeunload` handler with it.
  const blocker = useBlocker({
    shouldBlockFn: ({ current, next }) => current.pathname !== next.pathname,
    disabled: paths.size === 0,
    withResolver: true,
  });

  // An alert dialog: a click outside it does nothing, so the navigation stays blocked, as on Stay. Escape is Stay.
  return (
    <ConfirmDialog
      open={blocker.status === "blocked"}
      title={m.store_editor_leave_title({ count: paths.size })}
      description={m.store_editor_leave_description({ paths: unsavedPathsText(paths) })}
      confirmLabel={m.store_editor_leave_discard()}
      cancelLabel={m.store_editor_leave_stay()}
      destructive
      onConfirm={() => blocker.proceed?.()}
      onCancel={() => blocker.reset?.()}
    />
  );
}
