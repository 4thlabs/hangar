import { cn } from "cn";
import { createContext, use, type ReactNode } from "react";
import { Spinner } from "#modules/common/ui/spinner.tsx";

// How what a read shows comes in, one rule for every page, card and widget (#268). The timing is the theme's, in
// `styles.css`: the loader shows past `--animation-delay-loader`, and what waited fades in over
// `--animation-duration-fade`. Under `prefers-reduced-motion` nothing fades, and the loader still waits its delay: the
// animation's duration goes to 0, not the animation, whose delay holds the loader back.

/** The classes that fade an element in as it mounts. */
const fadeIn = "animate-in fade-in-0 animation-duration-fade motion-reduce:animation-duration-0";

/** The same, on each child of the element: written whole, as Tailwind reads the classes in the source. */
const fadeInChildren = "*:animate-in *:fade-in-0 *:animation-duration-fade *:motion-reduce:animation-duration-0";

type PendingProps = {
  /** What is read, as `Reading the backups…`: the loader's words. */
  label: string;
  /** The size of what the read will show, so that nothing moves when it comes. */
  className?: string;
};

/**
 * The place of what a read will show, while it waits: transparent, of the size its class gives, with no fill and no
 * pulse, so that a fast read shows nothing before its content. Past `--animation-delay-loader`, a loader fades in and
 * says what is read. The delay is the animation's, `fill-mode-backwards` keeping the loader unseen until it starts: no
 * timer and no state.
 */
export function Pending({ label, className }: PendingProps) {
  return (
    <div data-slot="pending" aria-busy="true" className={cn("flex items-center justify-center", className)}>
      <p
        role="status"
        className={cn("flex items-center gap-2 text-sm text-muted-foreground delay-loader fill-mode-backwards", fadeIn)}
      >
        <Spinner aria-hidden="true" />
        {label}
      </p>
    </div>
  );
}

type FadeInProps = {
  /** Whether the read waited: what was in the cache already shows at once, never faded. */
  waited: boolean;
  children: ReactNode;
};

/**
 * What a read shows, faded in when it waited, at once when it did not. Its box is `contents`, which cannot carry an
 * opacity, so each of its children fades: the grid or the flex of the place lays them out as if it held them itself.
 * A child that mounts later, as an alert, fades in too.
 */
export function FadeIn({ waited, children }: FadeInProps) {
  return (
    <FadeInPartsContext value={false}>
      <div data-slot="fade-in" className={cn("contents", waited && fadeInChildren)}>
        {children}
      </div>
    </FadeInPartsContext>
  );
}

/**
 * Whether the parts of what a read shows fade in, for a card whose frame stays from its placeholder to its content, as
 * a widget's: only what the content adds fades, through `useFadeInPart`.
 */
const FadeInPartsContext = createContext(false);

/** Gives its children's parts the fade of `FadeIn`, through `useFadeInPart`, when the read waited. */
export function FadeInParts({ waited, children }: FadeInProps) {
  return <FadeInPartsContext value={waited}>{children}</FadeInPartsContext>;
}

/** The classes of a part of what a read shows, under `FadeInParts`: its fade when the read waited, else none. */
export function useFadeInPart(): string | undefined {
  return use(FadeInPartsContext) ? fadeIn : undefined;
}
