import { act, cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { watchPendings } from "#mock/watch-pendings.ts";

afterEach(cleanup);

/** A `Pending`'s box as the page commits it, with no router to read its delay from. */
const box = <div data-slot="pending" />;

/** A task later: the DOM's records of what was committed meanwhile delivered. */
const nextTask = () => act(() => new Promise<void>(resolve => setTimeout(resolve, 0)));

describe("watchPendings", () => {
  it("counts a Pending committed before a wait, then gone", async () => {
    const pendings = watchPendings();
    const { rerender } = render(box);

    await nextTask();
    rerender(<p>Read</p>);

    expect(pendings()).toHaveLength(1);
  });

  it("counts a Pending committed right before it is read, nothing awaited", () => {
    const pendings = watchPendings();

    render(box);

    expect(pendings()).toHaveLength(1);
  });

  it("counts a Pending inside what a commit added once, as many times as it is read", async () => {
    const pendings = watchPendings();

    render(<section>{box}</section>);
    await nextTask();

    expect(pendings()).toHaveLength(1);
    expect(pendings()).toHaveLength(1);
  });
});
