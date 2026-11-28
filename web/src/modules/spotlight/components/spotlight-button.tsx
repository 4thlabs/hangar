import { TextSearchIcon } from "lucide-react";
import { Button } from "#modules/common/ui/button.tsx";
import { Tooltip, TooltipContent, TooltipTrigger } from "#modules/common/ui/tooltip.tsx";
import { shortcutLabel, spotlightPlatform, spotlightShortcut } from "#modules/spotlight/helpers/spotlight.ts";
import { m } from "#paraglide/messages.js";

type SpotlightButtonProps = {
  onOpen: () => void;
  /** Called as the pointer enters it or the focus reaches it: it will likely be pressed. */
  onPreload: () => void;
};

/**
 * Opens the palette on every source: the way in where there is no keyboard. Its own icon, so that it does not pass for
 * the page search's magnifier next to it on phones.
 */
export function SpotlightButton({ onOpen, onPreload }: SpotlightButtonProps) {
  const shortcut = shortcutLabel(spotlightShortcut, spotlightPlatform(navigator.userAgent));

  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <Button
            variant="ghost"
            size="icon"
            aria-label={m.spotlight_palette_search_everywhere()}
            onClick={onOpen}
            onPointerEnter={onPreload}
            onFocus={onPreload}
          />
        }
      >
        <TextSearchIcon />
      </TooltipTrigger>
      <TooltipContent>{m.spotlight_palette_search_everywhere_shortcut({ shortcut })}</TooltipContent>
    </Tooltip>
  );
}
