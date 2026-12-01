import { cn } from "cn";
import { createContext, use, type ReactNode } from "react";
import { Spinner } from "#modules/common/ui/spinner.tsx";

// How what a read shows comes in, one rule for every page, card and widget (#268). The timing is the theme's, in
// `styles.css`: the loader shows past `--animation-delay-loader`, and it and what a read shows, from the cache or not,
// fade in over `--animation-duration-fade` as they mount. Under `prefers-reduced-motion` nothing fades, and the loader
// still waits its delay: the animation's duration goes to 0, not the animation, whose delay holds the loader back.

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

type FadeInProps = { children: ReactNode };

/**
 * What a read shows, faded in as it mounts, from the cache or not. Its box is `contents`, which cannot carry an
 * opacity, so each of its children fades: the grid or the flex of the place lays them out as if it held them itself.
 * A child that mounts later, as an alert or the rows of another filter, fades in too; one that stays does not.
 */
export function FadeIn({ children }: FadeInProps) {
  return (
    // Its parts do not fade again inside the whole.
    <FadeInPartsContext value={false}>
      <div data-slot="fade-in" className={`contents ${fadeInChildren}`}>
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

/** Gives its children's parts the fade of `FadeIn`, through `useFadeInPart`. */
export function FadeInParts({ children }: FadeInProps) {
  return <FadeInPartsContext value>{children}</FadeInPartsContext>;
}

/** The classes of a part of what a read shows: its fade under `FadeInParts`, else none. */
export function useFadeInPart(): string | undefined {
  return use(FadeInPartsContext) ? fadeIn : undefined;
}

/**
 * The classes of a line that comes with what a read shows, as the border under a widget's header, whose place its
 * fallback kept in a transparent colour: the line's colour fades in under `FadeInParts`, else none.
 */
export function useFadeInLine(): string | undefined {
  return use(FadeInPartsContext) ? "animate-line-in motion-reduce:animation-duration-0" : undefined;
}

/** Whether a `FadeInParts` above fades the parts of what a read shows, which then need no `FadeIn` of their own. */
export function useFadesInParts(): boolean {
  return use(FadeInPartsContext);
}
