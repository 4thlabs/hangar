import { defineConfig, mergeConfig } from "vitest/config";
import vite from "./vite.config.ts";

export default mergeConfig(
  vite,
  // `setup.ts` puts the tests' calls on msw's network (ADR 0002, decision 13). Vitest reads every stylesheet as empty
  // but `styles.css`, which Tailwind compiles for `styles.test.ts`: only `main.tsx` imports it, which no test loads.
  defineConfig({
    test: {
      environment: "happy-dom",
      setupFiles: ["./src/mock/setup.ts"],
      css: { include: [/\/src\/styles\.css(\?|$)/] },
    },
  }),
);
