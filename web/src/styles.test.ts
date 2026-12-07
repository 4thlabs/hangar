import { expect, it } from "vitest";
// Compiled by Tailwind's Vite plugin, as the build compiles it: `css.include` in `vitest.config.ts` lets it through.
import styles from "./styles.css?inline";

// No test can see the browser's overscroll: this checks the rule the page is built with (#271).
it("stops the page's vertical bounce when the main pointer is a trackpad or a mouse, not a touch screen", () => {
  expect(styles).toMatch(
    /@media \(hover: hover\) and \(pointer: fine\) \{\s*html,\s*body \{\s*overscroll-behavior-y: none;\s*\}/,
  );
});

// What a read shows on a page comes in at once, its fade's switch kept at 0ms (#305).
it("shows what a read brings at once, with no fade, and leaves a wait's delay to the router", () => {
  expect(styles).toMatch(/--animation-duration-fade: 0ms;/);
  // No delay of the theme: the router's `defaultPendingMs` is the one value.
  expect(styles).not.toMatch(/--animation-delay-loader:/);
});
