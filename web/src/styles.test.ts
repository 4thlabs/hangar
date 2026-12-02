import { expect, it } from "vitest";
// Compiled by Tailwind's Vite plugin, as the build compiles it: `css.include` in `vitest.config.ts` lets it through.
import styles from "./styles.css?inline";

// No test can see the browser's overscroll: this checks the rule the page is built with (#271).
it("stops the page's vertical bounce under a trackpad or a mouse only, so a touch screen keeps its pull-to-refresh", () => {
  expect(styles).toMatch(
    /@media \(hover: hover\) and \(pointer: fine\) \{\s*html \{\s*overscroll-behavior-y: none;\s*\}/,
  );
});
