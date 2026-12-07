import { cn } from "cn";
import type { ReactNode } from "react";
import { usePendingDelay } from "#modules/common/hooks/use-pending-delay.ts";
import { m } from "#paraglide/messages.js";

// How a wait shows, one rule for every page, card and widget (#356). A page waits for its loader's reads, and the
// router keeps the page it leaves meanwhile: past its `defaultPendingMs`, the new page's place shows `PagePending`. A
// wait inside a page already shown, as a sheet's or a card's after its loader's read failed, shows nothing for the same
// delay, then the same still bar: `Pending`. What a read shows on a page fades in over the theme's
// `--animation-duration-fade`, in `styles.css`, as it mounts; a widget's never fades. Under `prefers-reduced-motion`
// nothing fades, and a wait still keeps its delay: the animation's duration goes to 0, not the animation, whose delay
// holds the bar back.

/** The classes that fade an element in as it mounts. */
const fadeIn = "animate-in fade-in-0 animation-duration-fade motion-reduce:animation-duration-0";

/** The same, on each child of the element: written whole, as Tailwind reads the classes in the source. */
const fadeInChildren = "*:animate-in *:fade-in-0 *:animation-duration-fade *:motion-reduce:animation-duration-0";

type StillBarProps = {
  /** What is read, as `Reading the backups…`, which a screen reader hears. */
  label: string;
  className?: string | undefined;
  /** How long the bar shows nothing, as a CSS time, before it fades in; none shows it at once. */
  delay?: string;
};

/**
 * The place of what a read will show: a still bar, a widget's look (`WidgetPending`), with no pulse and no spinner, and
 * a status line that shows nothing, so that a screen reader still hears what is read.
 */
function StillBar({ label, className, delay }: StillBarProps) {
  return (
    <div data-slot="pending" aria-busy="true" className={cn("flex items-center", className)}>
      <div
        aria-hidden="true"
        className={cn("h-2 w-full rounded-md bg-muted", delay !== undefined && `fill-mode-backwards ${fadeIn}`)}
        style={delay === undefined ? undefined : { animationDelay: delay }}
      />
      <p role="status" className="sr-only">
        {label}
      </p>
    </div>
  );
}

type PendingProps = {
  /** What is read, as `Reading the backups…`, which a screen reader hears. */
  label: string;
  /** The size of what the read will show, so that nothing moves when it comes. */
  className?: string;
};

/**
 * The place of what a read will show, while it waits inside a page already shown: a sheet's, a dialog's, a card's
 * whose loader's read failed and that reads again, `QueryRegion`'s fallback. Of the size its class gives, it shows
 * nothing for the router's delay, then the still bar, so that a fast read shows nothing before its content. The delay
 * is the animation's own, `fill-mode-backwards` keeping the bar unseen until it starts: no timer and no state.
 */
export function Pending({ label, className }: PendingProps) {
  return <StillBar label={label} className={className} delay={usePendingDelay()} />;
}

/**
 * The router's pending component: the place of a page whose loader has not settled past the router's delay, which the
 * frame keeps around it. It shows the still bar at once, the delay waited already.
 */
export function PagePending() {
  return (
    <main>
      <StillBar label={m.common_region_reading()} />
    </main>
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
