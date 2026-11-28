import { useEffect, useEffectEvent } from "react";
import type { SpotlightSource } from "#modules/common/helpers/spotlight-items.ts";
import {
  isTextField,
  matchesShortcut,
  shortcutTypesText,
  spotlightPlatform,
  spotlightShortcut,
  type SpotlightKeyboardLayout,
} from "#modules/spotlight/helpers/spotlight.ts";

/**
 * Opens the palette on its own shortcut, with no scope, or narrowed to a source on that source's: `onOpen` gets the
 * source's id, or `null`. One listener for all of them, on the window.
 */
export function useSpotlightShortcuts(sources: readonly SpotlightSource[], onOpen: (scope: string | null) => void) {
  const handleKeyDown = useEffectEvent((event: KeyboardEvent, layout: SpotlightKeyboardLayout | null) => {
    const platform = spotlightPlatform(navigator.userAgent);

    if (matchesShortcut(spotlightShortcut, event, platform, layout)) {
      event.preventDefault();
      onOpen(null);

      return;
    }

    const isTyping = isTextField(event.target);

    const source = sources.find(
      candidate =>
        matchesShortcut(candidate.shortcut, event, platform, layout) &&
        !(isTyping && shortcutTypesText(candidate.shortcut, platform)),
    );

    if (source) {
      event.preventDefault();
      onOpen(source.id);
    }
  });

  useEffect(() => {
    let layout: SpotlightKeyboardLayout | null = null;

    // Read again whenever the window regains focus: the layout may have been switched meanwhile.
    function readLayout() {
      void navigator.keyboard?.getLayoutMap().then(
        current => {
          layout = current;
        },
        (error: unknown) => console.error("Could not read the keyboard layout", error),
      );
    }

    function keyDown(event: KeyboardEvent) {
      handleKeyDown(event, layout);
    }

    readLayout();
    window.addEventListener("focus", readLayout);
    window.addEventListener("keydown", keyDown);

    return () => {
      window.removeEventListener("focus", readLayout);
      window.removeEventListener("keydown", keyDown);
    };
  }, []);
}
