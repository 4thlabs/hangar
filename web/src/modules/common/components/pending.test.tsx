import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { inRouter } from "#mock/in-router.tsx";
import { FadeIn, PagePending, Pending } from "#modules/common/components/pending.tsx";

afterEach(cleanup);

/** The still bar of the place `Pending` holds. */
function barOf(container: HTMLElement): HTMLElement | null {
  return container.querySelector("[data-slot=pending] > [aria-hidden=true]");
}

// jsdom applies no CSS: these check the classes.
describe("Pending", () => {
  it("keeps the size of what it waits for, a still bar in it, with no pulse and no spinner", () => {
    const { container } = render(inRouter(<Pending className="h-24 w-full" label="Reading the jobs…" />));
    const place = container.querySelector("[data-slot=pending]");

    expect(place?.classList.contains("h-24")).toBe(true);
    expect(place?.getAttribute("aria-busy")).toBe("true");
    expect([...(barOf(container)?.classList ?? [])]).toEqual(
      expect.arrayContaining(["h-2", "w-full", "rounded-md", "bg-muted"]),
    );

    expect(container.querySelector(".animate-pulse, .animate-spin, svg")).toBeNull();
  });

  it("says what is read to a screen reader alone, in a status line that shows nothing", () => {
    render(inRouter(<Pending label="Reading the jobs…" />));

    const status = screen.getByRole("status");

    expect(status.textContent).toBe("Reading the jobs…");
    expect(status.classList.contains("sr-only")).toBe(true);
  });

  it("shows nothing for the router's delay, then its bar, faded in, and only waits it under reduced motion", () => {
    const { container } = render(inRouter(<Pending label="Reading the tasks…" />));
    const bar = barOf(container);

    // The router's own `defaultPendingMs`, which it waits before its pending page: one delay for every wait.
    expect(bar?.style.animationDelay).toBe("1000ms");
    expect([...(bar?.classList ?? [])]).toEqual(
      expect.arrayContaining([
        "animate-in",
        "fade-in-0",
        "fill-mode-backwards",
        "animation-duration-fade",
        "motion-reduce:animation-duration-0",
      ]),
    );

    // Not `animate-none`, which would drop the delay and show the bar at once.
    expect(bar?.classList.contains("motion-reduce:animate-none")).toBe(false);
  });

  it("takes no `page`: every wait inside a page keeps the router's delay", () => {
    // @ts-expect-error -- `page` is gone: a page waits for its loader, and the router shows its place past the delay.
    render(inRouter(<Pending label="Reading Docker…" page />));

    expect(screen.getByRole("status").textContent).toBe("Reading Docker…");
  });
});

describe("PagePending", () => {
  it("shows the still bar at once, as the router shows it past its delay already", () => {
    const { container } = render(<PagePending />);
    const bar = barOf(container);

    expect(container.querySelector("main [data-slot=pending]")).not.toBeNull();
    expect(bar?.style.animationDelay).toBe("");
    expect(
      [...(bar?.classList ?? [])].filter(name => name.includes("animate-") || name.includes("fill-mode-")),
    ).toEqual([]);

    expect(screen.getByRole("status").textContent).toBe("Reading…");
  });
});

describe("FadeIn", () => {
  it("fades in each of its children, in a box that lays out nothing", () => {
    render(
      <FadeIn>
        <p>read</p>
      </FadeIn>,
    );

    const box = screen.getByText("read").parentElement;

    expect([...(box?.classList ?? [])]).toEqual(
      expect.arrayContaining([
        "contents",
        "*:animate-in",
        "*:fade-in-0",
        "*:animation-duration-fade",
        "*:motion-reduce:animation-duration-0",
      ]),
    );
  });

  it("gives its fade no delay and no fill mode, so that a fade of 0ms shows its children at once", () => {
    render(
      <FadeIn>
        <p>read</p>
      </FadeIn>,
    );

    const classes = [...(screen.getByText("read").parentElement?.classList ?? [])];

    expect(classes.filter(name => name.includes("delay-") || name.includes("fill-mode-"))).toEqual([]);
  });
});
