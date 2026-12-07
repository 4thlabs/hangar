import { cn } from "cn";
import type { ReactNode } from "react";
import { Spinner } from "#modules/common/ui/spinner.tsx";

// How what a read shows comes in, one rule for every page, card and widget (#268), but that a widget never fades, its
// loader aside. The timing is the theme's, in `styles.css`: a page's loader shows past `--animation-delay-loader`, a
// component's at once (#351), and the loader and what a read shows on a page, from the cache or not, fade in over
// `--animation-duration-fade` as they mount. Under `prefers-reduced-motion` nothing fades, and a page's loader still
// waits its delay: the animation's duration goes to 0, not the animation, whose delay holds the loader back.

/** The classes that fade an element in as it mounts. */
const fadeIn = "animate-in fade-in-0 animation-duration-fade motion-reduce:animation-duration-0";

/** The same, on each child of the element: written whole, as Tailwind reads the classes in the source. */
const fadeInChildren = "*:animate-in *:fade-in-0 *:animation-duration-fade *:motion-reduce:animation-duration-0";

type PendingProps = {
  /** What is read, as `Reading the backups…`: the loader's words. */
  label: string;
  /** The size of what the read will show, so that nothing moves when it comes. */
  className?: string;
  /**
   * A place of a page waiting for its first read: its loader waits `--animation-delay-loader`. That is a route's main
   * place, or a part of a page made only of parts, as `/settings`'s cards and the app editor's. A component's, which
   * waits inside a page already shown, on an action, is the default, and shows it at once.
   */
  page?: boolean;
};

/**
 * The place of what a read will show, while it waits: transparent, of the size its class gives, with no fill and no
 * pulse, and a loader that fades in and says what is read. A page waits `--animation-delay-loader`, the theme's, before
 * its loader, so that a fast read shows nothing before its content; a component, inside a page already shown, shows it
 * at once, as a sheet or a dialog opened by a click (#351). The delay is the animation's own, `fill-mode-backwards`
 * keeping the loader unseen until it starts: no timer and no state.
 */
export function Pending({ label, className, page = false }: PendingProps) {
  return (
    <div data-slot="pending" aria-busy="true" className={cn("flex items-center justify-center", className)}>
      <p
        role="status"
        className={cn(
          "flex items-center gap-2 text-sm text-muted-foreground",
          page && "delay-loader fill-mode-backwards",
          fadeIn,
        )}
      >
        <Spinner aria-hidden="true" />
        {label}
      </p>
    </div>
  );
}

type FadeInProps = { children: ReactNode };

/**
 * What a read shows on a page, faded in as it mounts, from the cache or not; a widget's never fades. Its box is
 * `contents`, which cannot carry an opacity, so each of its children fades: the grid or the flex of the place lays
 * them out as if it held them itself. A child that mounts later, as an alert or the rows of another filter, fades in
 * too; one that stays does not.
 */
export function FadeIn({ children }: FadeInProps) {
  return (
    <div data-slot="fade-in" className={`contents ${fadeInChildren}`}>
      {children}
    </div>
  );
}
