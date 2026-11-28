import { createMemoryHistory } from "@tanstack/react-router";
import { describe, expect, it } from "vitest";
import { mayLeave } from "#modules/common/helpers/may-leave.ts";

/** A history on `/store/alpha/edit`, as the router's, which a guard blocks through. */
const historyAtEditor = () => createMemoryHistory({ initialEntries: ["/store/alpha/edit"] });

describe("mayLeave", () => {
  it("lets the page leave when no guard is registered", async () => {
    expect(await mayLeave(historyAtEditor(), "/login")).toBe(true);
  });

  it("asks each guard, with where the page is and where it would go, and is kept by the one that blocks", async () => {
    const history = historyAtEditor();
    const asked: string[] = [];

    history.block({
      blockerFn: ({ currentLocation, nextLocation, action }) => {
        asked.push(`${action} ${currentLocation.pathname} -> ${nextLocation.pathname}${nextLocation.search}`);

        return true;
      },
    });

    expect(await mayLeave(history, "/login?from=menu")).toBe(false);
    expect(asked).toEqual(["REPLACE /store/alpha/edit -> /login?from=menu"]);
  });

  it("lets the page leave once every guard let it, one that asked the user included", async () => {
    const history = historyAtEditor();

    history.block({ blockerFn: () => false });
    history.block({ blockerFn: () => Promise.resolve(false) });

    expect(await mayLeave(history, "/login")).toBe(true);
  });
});
