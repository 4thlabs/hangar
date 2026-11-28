import { useBlocker, type ShouldBlockFn } from "@tanstack/react-router";
import { useEffect, useState, type Dispatch, type SetStateAction } from "react";
import { ConfirmDialog } from "#modules/common/components/confirm-dialog.tsx";
import { unsavedPathsText } from "#modules/store/helpers/unsaved-paths.ts";
import { m } from "#paraglide/messages.js";

/** A navigation the guard holds until it is answered: `answer(true)` lets it go, `answer(false)` keeps the page. */
type HeldNavigation = { answer: (leave: boolean) => void };

/**
 * The router's question to the guard, made once: a navigation that leaves the editor, to another path, is held until
 * the user answers. One is held at a time: a new one answers the one held before as Stay, so that what waits on that
 * one, as a sign-out asking first, is never left waiting.
 */
function holdingNavigations(setHeld: Dispatch<SetStateAction<HeldNavigation | null>>): ShouldBlockFn {
  let latest: HeldNavigation | null = null;

  return ({ current, next }) => {
    if (current.pathname === next.pathname) {
      return false;
    }

    latest?.answer(false);

    return new Promise<boolean>(resolve => {
      const held: HeldNavigation = {
        answer: leave => {
          resolve(!leave);

          if (latest === held) {
            latest = null;
            setHeld(null);
          }
        },
      };

      latest = held;
      setHeld(held);
    });
  };
}

/**
 * Asks before the page leaves an editor whose files are not all saved, naming them: Stay keeps the drafts, Discard
 * and leave goes. A reload or a closed tab asks too, in the browser's own words. Nothing is asked while every file is
 * saved, nor for a navigation that stays on the same editor.
 */
export function UnsavedFilesGuard({ paths }: { paths: ReadonlySet<string> }) {
  const [held, setHeld] = useState<HeldNavigation | null>(null);
  // The files the dialog names: those unsaved when the last navigation was held, kept until it is answered and while
  // the dialog closes, as a save may end meanwhile.
  const [shown, setShown] = useState<{ held: HeldNavigation | null; paths: ReadonlySet<string> }>({ held, paths });
  // Made once: the router registers the blocker again whenever its function changes, its `beforeunload` handler too.
  const [shouldBlockFn] = useState(() => holdingNavigations(setHeld));

  if (held && held !== shown.held) {
    setShown({ held, paths });
  }

  // Registered only while a file is unsaved: the router's `beforeunload` handler with it.
  useBlocker({ shouldBlockFn, disabled: paths.size === 0 });

  // A save that ended while the dialog was open may leave nothing unsaved: the navigation goes, as nothing is lost.
  useEffect(() => {
    if (held && paths.size === 0) {
      held.answer(true);
    }
  }, [held, paths.size]);

  // A navigation held when the editor goes, replaced by an error or a page not found, is answered as Stay: what waits
  // on it, as a sign-out asking first, is not left waiting.
  useEffect(() => () => held?.answer(false), [held]);

  // An alert dialog: a click outside it does nothing, so the navigation stays held, as on Stay. Escape is Stay.
  return (
    <ConfirmDialog
      open={held !== null && paths.size > 0}
      title={m.store_editor_leave_title({ count: shown.paths.size })}
      description={m.store_editor_leave_description({ paths: unsavedPathsText(shown.paths) })}
      confirmLabel={m.store_editor_leave_discard()}
      cancelLabel={m.store_editor_leave_stay()}
      destructive
      onConfirm={() => held?.answer(true)}
      onCancel={() => held?.answer(false)}
    />
  );
}
