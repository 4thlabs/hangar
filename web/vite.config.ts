import { paraglideVitePlugin } from "@inlang/paraglide-js";
import babel from "@rolldown/plugin-babel";
import tailwindcss from "@tailwindcss/vite";
import { tanstackRouter } from "@tanstack/router-plugin/vite";
import react, { reactCompilerPreset } from "@vitejs/plugin-react";
import { defineConfig, type Plugin, type Rolldown } from "vite";

/**
 * What a signed-in page loads before its own code, by the module each chunk starts from: the entry, which `index.html`
 * loads, and the component of `_app` (`_app/route.tsx`), the frame every signed-in page is shown in. `/login` loads less.
 */
const firstLoad = ["index.html", "src/routes/_app/route.tsx?tsr-split=component"];

/**
 * The most `firstLoad` may weigh, minified, in kB as Vite prints them: their chunks, the chunks these import, and their
 * CSS, a little above their size, 790.20 kB at #220. A change that brings a page's code into the entry or the frame
 * fails the build, which says by how much. Raised from 790 by #220: the options and fetchers orval writes for the routes
 * of the services stay in `generated.ts`, the module the shell imports, whichever page uses them. Raised from 795 by
 * #179, at 801.27 kB: the swarm's eleven routes in `generated.ts`, the classes of `/cluster` in the one stylesheet
 * Tailwind writes for every page, and the words of the log panel, `common`'s since the swarm's service logs use it too,
 * in the chunk of the shell's words. Raised from 805 by #180, at 815.92 kB, 14.65 above #179: 9.08 for
 * the search palette's button, its shortcuts and its two sources in the frame, the palette and its items loaded at its
 * first opening, and preloaded when the browser is idle (#230); 2.44 for `/user/settings`, its route and the user menu's link to it, its card's radio items kept out
 * of the frame in `ui/dropdown-menu-radio.tsx`; and 3.13 for the routes of the spotlight and of the self-update in
 * `generated.ts`, the options of the settings' Hangar tab, which the route's loader warms, and the words of their codes.
 * Raised from 820 by #268, at 820.41 kB, 1.18 above main: `Pending` and `FadeIn`, the loader and the fade of every
 * region, in the frame with `QueryRegion`, and their classes in the one stylesheet. Raised from 825 by #281, at 827.89
 * kB, 2.98 above main: the tab's follow stream, which the frame opens for every page, its hook, its body, `staleAfter`,
 * what it tells after a loss, its 401 that goes to `/login`, and the keys of the disconnected marks; the options of the
 * services' reads stay out of it. Raised from 830 by #315, at 830.04 kB, 0.42 above main: the query string orval writes
 * into `getDockerLogsUrl` and `getSwarmServiceLogsUrl` for the logs' `tail`, which the page does not send.
 */
const firstLoadBudgetKb = 835;

/**
 * The modules whose chunks may load CodeMirror, the routes' components that edit a file: about 430 kB, which any other
 * page would load for nothing. `CodeEditorBox` imports it statically, so that it comes with the route's code (#343).
 */
const codeMirrorLoaders = [
  "src/routes/_app/settings/index.tsx?tsr-split=component",
  "src/routes/_app/store/$id.edit.tsx?tsr-split=component",
  "src/routes/_app/store/new.tsx?tsr-split=component",
];

/** The chunk `fileName` and every chunk it imports statically, which the browser loads with it, added to `loaded`. */
function loadedWith(bundle: Rolldown.OutputBundle, fileName: string, loaded: Set<string>): Set<string> {
  const chunk = bundle[fileName];

  if (loaded.has(fileName) || chunk?.type !== "chunk") {
    return loaded;
  }

  loaded.add(fileName);

  for (const imported of chunk.imports) {
    loadedWith(bundle, imported, loaded);
  }

  for (const css of chunk.viteMetadata?.importedCss ?? []) {
    loaded.add(css);
  }

  return loaded;
}

/** The bytes of the chunk or asset `fileName` of `bundle`. */
function bytesOf(bundle: Rolldown.OutputBundle, fileName: string): number {
  const file = bundle[fileName];

  if (file === undefined) {
    return 0;
  }

  if (file.type === "chunk") {
    return Buffer.byteLength(file.code);
  }

  return typeof file.source === "string" ? Buffer.byteLength(file.source) : file.source.byteLength;
}

/**
 * Fails the build when the chunks of `modules`, paths from Vite's root, weigh more than `limitKb` with the chunks they
 * import and their CSS. A module with no chunk of its own, renamed or merged into another, fails it too: the budget
 * would no longer count it.
 */
function firstLoadBudget(modules: readonly string[], limitKb: number): Plugin {
  let root = "";

  return {
    name: "hangar:first-load-budget",
    apply: "build",
    configResolved(config) {
      root = config.root;
    },
    // After Vite's own hooks, which still rewrite the chunks' imports: the code measured is the code written.
    generateBundle: {
      order: "post",
      handler(_options, bundle) {
        const loaded = new Set<string>();

        for (const module of modules) {
          const chunk = Object.values(bundle).find(
            file => file.type === "chunk" && file.facadeModuleId === `${root}/${module}`,
          );

          if (chunk === undefined) {
            this.error(
              `no chunk starts from ${module}, which firstLoad in vite.config.ts names: say what replaced it.`,
            );
          }

          loadedWith(bundle, chunk.fileName, loaded);
        }

        const sizeKb = [...loaded].reduce((total, fileName) => total + bytesOf(bundle, fileName), 0) / 1000;

        if (sizeKb > limitKb) {
          this.error(
            `a signed-in page loads ${sizeKb.toFixed(2)} kB before its own code, in ${loaded.size} files, past its ` +
              `budget of ${limitKb} kB (firstLoadBudgetKb in vite.config.ts): import what it gained from a route's ` +
              "component, or raise the budget in the same change.",
          );
        }
      },
    },
  };
}

/**
 * Fails the build when a chunk that holds a module `holds` accepts, by its id, is loaded by a chunk that starts from a
 * module (the entry, a route's component, a lazy piece) other than `loaders`, or when one of `loaders` loads none of
 * them: a module renamed, or no longer loading them, would leave the check counting nothing. `what` names them in the
 * errors.
 */
function loadedOnlyBy(what: string, holds: (moduleId: string) => boolean, loaders: readonly string[]): Plugin {
  let root = "";

  return {
    name: "hangar:loaded-only-by",
    apply: "build",
    configResolved(config) {
      root = config.root;
    },
    generateBundle: {
      order: "post",
      handler(_options, bundle) {
        const chunks = Object.values(bundle).filter(file => file.type === "chunk");
        const held = new Set(chunks.filter(chunk => chunk.moduleIds.some(holds)).map(chunk => chunk.fileName));

        if (held.size === 0) {
          this.error(`no chunk holds ${what}, which vite.config.ts checks: say what replaced it.`);
        }

        // The modules whose chunks load one that holds `what`, with what they import: from Vite's root, or whole when
        // they are outside it.
        const loading = chunks.flatMap(({ facadeModuleId, fileName }) =>
          facadeModuleId !== null && [...loadedWith(bundle, fileName, new Set())].some(file => held.has(file))
            ? [facadeModuleId.startsWith(`${root}/`) ? facadeModuleId.slice(root.length + 1) : facadeModuleId]
            : [],
        );
        const problems = [
          ...loading.filter(loader => !loaders.includes(loader)).map(loader => `${loader} loads it`),
          ...loaders.filter(loader => !loading.includes(loader)).map(loader => `${loader} does not load it`),
        ];

        if (problems.length > 0) {
          this.error(
            `${what} may be loaded only by the modules vite.config.ts names, all of them: ${problems.join(", ")}. ` +
              "Import it from those alone, or change the list in the same change and say why. A module that does not " +
              "import it may load it too: the bundler can put one of its modules in a chunk that other pages share, " +
              "with code of their own.",
          );
        }
      },
    },
  };
}

/**
 * CodeMirror, by a module's id: the code editor, `common/components/code-editor.tsx`, and the modules of its
 * packages, `codemirror` and `@codemirror/*`, and of those they are built on, `@lezer/*`, `@marijn/find-cluster-break`,
 * `style-mod`, `w3c-keyname` and `crelt`.
 */
function isCodeMirror(moduleId: string): boolean {
  return (
    moduleId.endsWith("/src/modules/common/components/code-editor.tsx") ||
    /\/node_modules\/(?:codemirror|@codemirror\/[^/]+|@lezer\/[^/]+|@marijn\/find-cluster-break|style-mod|w3c-keyname|crelt)\//.test(
      moduleId,
    )
  );
}

export default defineConfig({
  plugins: [
    // The messages of `messages/en.json`, compiled as the dev server, the build and the tests start, and again as they
    // change, with the options of `project.inlang/paraglide.config.ts`. In Vite they are virtual modules: only the
    // entries `src/paraglide/messages.js` and `runtime.js` and their declarations are on disk, and each message is a
    // module Vite serves, so a page's chunk holds only the messages it calls. `paraglide-js compile`, first in
    // `package.json`'s scripts, writes every message to disk instead, for `tsc` and oxlint, with the same types.
    paraglideVitePlugin({ project: "./project.inlang" }),
    // Before React's plugin, as the router's asks. `tsr.config.json` says where the routes and their tree are, for the
    // plugin and `tsr generate` alike. Each route's components load with their page, the rest stays in the entry. Not
    // in the tests, whose pages would each wait for the first import of their chunk, past Testing Library's second:
    // the split is the build's, which the budget checks.
    tanstackRouter({ target: "react", autoCodeSplitting: process.env.VITEST === undefined }),
    tailwindcss(),
    react(),
    babel({ presets: [reactCompilerPreset()] }),
    firstLoadBudget(firstLoad, firstLoadBudgetKb),
    loadedOnlyBy("CodeMirror", isCodeMirror, codeMirrorLoaders),
  ],
  // `.vite/manifest.json` names the files Vite hashed, which the server's `.page(..)` keeps a year.
  build: { manifest: true },
  server: {
    proxy: {
      // The server's `url` in the workspace's Cargo.toml, `[[workspace.metadata.quoll.server]]`: the two change together.
      "/api": "http://127.0.0.1:3011",
    },
  },
});
