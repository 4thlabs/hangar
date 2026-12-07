import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { FadeIn, Pending } from "#modules/common/components/pending.tsx";

afterEach(cleanup);

// jsdom applies no CSS: these check the classes.
describe("Pending", () => {
  it("keeps the size of what it waits for, with no fill and no pulse", () => {
    const { container } = render(<Pending className="h-24 w-full" label="Reading the jobs…" />);
    const place = container.querySelector("[data-slot=pending]");
    const classes = [...(place?.classList ?? []), ...screen.getByRole("status").classList];

    expect(place?.classList.contains("h-24")).toBe(true);
    expect(place?.getAttribute("aria-busy")).toBe("true");
    expect(classes.filter(name => name.startsWith("bg-") || name === "animate-pulse")).toEqual([]);
  });

  it("shows a component's loader at once, faded in, with no delay", () => {
    render(<Pending label="Reading the jobs…" />);

    const loader = screen.getByRole("status");

    expect(loader.textContent).toBe("Reading the jobs…");
    expect([...loader.classList]).toEqual(
      expect.arrayContaining([
        "animate-in",
        "fade-in-0",
        "animation-duration-fade",
        "motion-reduce:animation-duration-0",
      ]),
    );

    expect([...loader.classList].filter(name => name.includes("delay-") || name.includes("fill-mode-"))).toEqual([]);
  });

  it("shows a page's loader past a delay, faded in, and only waits it under reduced motion", () => {
    render(<Pending label="Reading Docker…" page />);

    const loader = screen.getByRole("status");

    expect(loader.textContent).toBe("Reading Docker…");
    expect([...loader.classList]).toEqual(
      expect.arrayContaining([
        "animate-in",
        "fade-in-0",
        "delay-loader",
        "fill-mode-backwards",
        "animation-duration-fade",
        "motion-reduce:animation-duration-0",
      ]),
    );

    // Not `animate-none`, which would drop the delay and show the loader at once.
    expect(loader.classList.contains("motion-reduce:animate-none")).toBe(false);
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
