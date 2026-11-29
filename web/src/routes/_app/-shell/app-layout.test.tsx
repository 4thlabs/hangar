import { cleanup, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { renderAt } from "#mock/page.tsx";

afterEach(cleanup);

describe("the frame", () => {
  // jsdom applies no CSS and lays nothing out: the test checks the classes that keep the bar in place, not where the
  // browser draws it. The pages were checked by hand at a phone and a desktop width (#243).
  it("keeps the navbar at the top as the page scrolls, under the overlays, with the phone's search field under it", async () => {
    renderAt("/nowhere");

    const navbar = await screen.findByRole("banner");

    expect([...navbar.classList]).toEqual(expect.arrayContaining(["sticky", "top-0", "z-40"]));
    expect(navbar.contains(document.getElementById("navbar-search"))).toBe(true);
  });
});
