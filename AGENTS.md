# Conventions

Hangar is a server in Rust, in the Cargo workspace at the root, and its page in `web/`. The page follows
[`docs/web/CODING_RULES.md`](docs/web/CODING_RULES.md) and [ADR 0002](docs/adr/0002-web-design.md): read them before
writing or reviewing its code. The Rust code follows [`docs/rust/CODING_RULES.md`](docs/rust/CODING_RULES.md), as
[below](#rust).

## The page in `web/src`

ADR 0002's decisions 1 and 6, as #207 and #210 amended them: TanStack Router's own layout, modules kept apart, and
the routes in one folder per section.

```
main.tsx, page.ts, router.ts   the wiring: createPage, the router, the providers; no app/ folder
routes/                        one file per route = its page; _app/route.tsx is the shell, its pieces in _app/-shell/;
                               one folder per section under _app/; a page's tests beside it (apps/index.test.tsx)
modules/<d>/
  components/                  the pieces the pages are made of
  hooks/
  api/                         query and mutation options, keys, invalidation, services such as Session
  helpers/                     plain functions and consts, no React: search params, filters, formats; <d>-labels.ts,
                               the labels of its enums, which call m
modules/common/                what two modules or more share: ui/, components/, hooks/, api/, helpers/
libs/                          the API client, formats, preferences
paraglide/                     what Paraglide compiles from web/messages/en.json: generated and gitignored
```

The words are Paraglide 3's, in its typical Vite setup with its defaults, beside `src/`, as the maintainer decided on
2026-11-27 (#214):

```
web/
  project.inlang/settings.json         base locale en, locales [en], the message format plugin from node_modules
  project.inlang/paraglide.config.ts   Paraglide's options: outdir alone, which its Vite plugin has no default for
  messages/en.json                     every message, flat
  src/paraglide/                       what Paraglide compiles: generated and gitignored, like orval's generated.ts
```

A message's id is `<module>_<group>_<message>`, in `snake_case`: the module whose pages show it, one group, then the
message, as `apps_logs_button` and `common_shell_home_link`. A group or a message may take several words
(`apps_totals_running_containers`), and a message with no group of its own gets one (`common_actions_retry`). The code
calls it as `m.apps_logs_button()`, `import { m } from "#paraglide/messages.js"`, where the words are shown: no
alias of a group, and no call at a module's top level. A message that counts takes the number, and its forms are
Paraglide variants on it (`countPlural=one`, `countPlural=other`): no caller picks a plural. The labels of an enum are a
table of `m`'s functions in the module's `helpers/<d>-labels.ts`, `satisfies Record<ProjectStatus, () => string>`. The
rules, and how to add a message, are in [`docs/web/CODING_RULES.md`](docs/web/CODING_RULES.md#words).

The routes, as the maintainer decided on 2026-11-27 (#210):

```
routes/
  __root.tsx
  login.tsx                         /login, no shell and no guard
  _app/
    route.tsx                       the layout: the session guard and the shell
    -shell/                         the shell's pieces
    index.tsx  index.test.tsx       /
    apps/
      index.tsx  index.test.tsx     /apps
      $project.tsx                  /apps/:project
    store/
      index.tsx  index.test.tsx     /store
      new.tsx                       /store/new
      $id.edit.tsx  $id.edit.test.tsx   /store/:id/edit
    settings/
      index.tsx  index.test.tsx     /settings
    cluster/
      index.tsx                     /cluster
    user/
      settings.tsx  settings.test.tsx   /user/settings
    $.tsx                           not-found, in the frame
    -not-found-page.tsx
```

A folder per section, always, even for a section with one page, and no layout route inside a section: its pages are
siblings, so no file name needs a `_` escape. `store/$id.edit.tsx` keeps its dot. The layout is `_app/route.tsx`, with
everything it uses in `_app/`. A page's tests sit beside it. An index page's route id ends with `/`
(`useSearch({ from: "/_app/apps/" })`); links still go `to="/apps"`.

A card or a widget reads with `useQuery`, in the component that renders it, and shows the result through
`QueryRegion`, or `RenderRegion` when it reads nothing: ADR 0002's decision 4, as #203 amended it on the maintainer's
decision of 2026-11-27. No suspense read in a card.

A module imports only `common`, `#libs/...`, `#paraglide/...` and its own files, and `common` no other module: the
routes compose the modules. ESLint holds it, with `#modules/...` imports and no `..` segment, along with rule 4 on
`helpers/` (no React, no TanStack, only types from `api/`, `hooks/`, `components/`, `ui/`; `#paraglide/` allowed), no
import of `messages/en.json` anywhere, and no file directly under `modules/`. A file may sit at a module's root, as
`modules/widgets/widgets-registry.ts`, for what several of its levels use (#220); the level folders hold the rest.

## Import mapping

`web/package.json`'s:

```json
"imports": {
  "#libs/*": "./src/libs/*/index.ts",
  "#paraglide/*": "./src/paraglide/*",
  "#*": "./src/*"
}
```

Two rules, and they are not meant to grow: when a specifier does not resolve, add the missing `index.ts`, never a
per-library line. The third, `#paraglide/*`, is for what Paraglide compiles (#214). `web/tsconfig.json` mirrors the
three.

Do not retry these, all verified here:

- `**` is not a glob — the capture is substituted into every `*` (`#libs/env` →
  `src/libs/envenv/index.ts`).
- `"./src/libs/*"` — ESM does no directory-to-`index.ts` lookup; vite accepts it, plain Node does
  not.
- A fallback array recovers from an invalid target, not a missing file.
- A suffix after the star (`"#libs/*.ts"`) works in Node but not in vite, which builds the regex
  without escaping the dot: `#libs/widgets` silently resolves to `src/libs/widg.ts`.

## Classes

`web/` has no class made only of static members (ADR 0002, decision 7), which ESLint's `no-restricted-syntax` holds:

- **What has no state is module functions and consts**, imported by name. A function's name carries its context.

  ```ts
  // modules/settings/helpers/job-text.ts
  export const jobsPollMs = 1000;

  export function askedAgainText(asked: JobRun): string {
    const job = jobName(asked.job);

    return asked.state === "running" ? settingsMessages.jobs.runs({ job }) : settingsMessages.jobs.waits({ job });
  }
  ```

- **What has state or dependencies is a class created with `new`**, its dependencies as constructor arguments. Its one
  instance is created in `createPage` (`web/src/page.ts`), and a test builds its own with `new`, with no module
  mock.

  ```ts
  // modules/auth/api/session.ts
  export class Session {
    readonly #queryClient: QueryClient;

    constructor(queryClient: QueryClient) {
      this.#queryClient = queryClient;
    }

    async require(): Promise<SessionUser> {
      /* ensureQueryData, or a redirect to /login */
    }
  }
  ```

- **A helper of one hook that needs the hook's values is a closure of that hook**, not a class. One that several of
  its effects call is a module function beside it, taking what it needs, as `changeNotifications(queryClient, change)`:
  as a closure it would be a dependency of each effect, which `exhaustive-deps` asks to wrap in a `useCallback`.

  ```ts
  export function useComposeStream() {
    const queryClient = useQueryClient();
    const readBatchesAgain = () => void queryClient.invalidateQueries({ queryKey: composeQueries.batches().queryKey });
    const readDockerAgain = () => void queryClient.invalidateQueries({ queryKey: allDockerQueries });

    const stream = useEventStream<ComposeEvent, ComposeOutputState>(() => emptyComposeOutput([]), {
      fold: applyComposeEvents,
      isEnd: event => event.kind === "end",
      onOpen: readBatchesAgain,
      onEnd: readDockerAgain,
    });
    // ...
  }
  ```

- `static` stays only for a real factory or constant of a class that has instances, as `Preferences.fromCookies` or
  `WidgetIcon.dashboard`. `ApiError extends Error` and the test doubles with instances are classes as before.

## Responsive layouts

One tree, never one per breakpoint: a subtree hidden with `md:hidden` is still mounted, and every
control in it runs twice with its own state, effects and subscriptions. Use one grid with explicit
`col-start-*` (an element hidden below `md` is not a grid item, so the rest shifts) and carry the
differences as classes on a single element.

## Code readability

The readability rules are in [`docs/web/CODING_RULES.md`](docs/web/CODING_RULES.md#readability).

## Rust

The server is in Rust, in the Cargo workspace at the root, which the image runs. Hangar 1.x was a Waku app, which #181
removed. The TypeScript conventions are above and in `docs/web/CODING_RULES.md`. The Rust code follows
[`docs/rust/CODING_RULES.md`](docs/rust/CODING_RULES.md): read it before writing or reviewing Rust.

```
Cargo.toml        # the workspace: members = ["crates/*"], the shared settings and lints, `cargo quoll`'s config
crates/
├── core/         # hangar-core, the library: no web framework, quoll's client alone
├── cli/          # hangar-cli, the binary `hangar`, on the core
├── api/          # hangar-api, the server's contract in quoll: one `quoll::group!` per area, its OpenAPI document
└── server/       # hangar-server, the binary `hangar-server`, on the core and the contract
web/              # the server's page: a Vite SPA on the TanStack Query hooks orval writes from the document
```

`web/` is a package of its own. The root keeps only the repository's tooling, a private package with Prettier and ESLint
alone. `web/` follows [`docs/web/CODING_RULES.md`](docs/web/CODING_RULES.md), with the import mapping above, the root's
Prettier and ESLint (`npm run lint` covers `web/src`), and its own oxlint for the rules that read types
(`npm run lint --prefix web`). Its `src/libs/api/generated.ts`, its MSW handlers `generated.msw.ts`, and
`web/openapi.json` are written by `cargo quoll gen`, never committed. Its `src/routeTree.gen.ts` is not committed
either: TanStack Router writes it from the route files of `src/routes/`, by its Vite plugin in `vite` and the tests, and
by `tsr generate` at the start of the `build`, `typecheck` and `lint` scripts, which run `tsc` and oxlint before Vite.
Nor is its `src/paraglide/`: Paraglide compiles it from `messages/en.json`, by its Vite plugin in `vite` and the tests,
as virtual modules but for its entries, and by `paraglide-js compile` first in the same three scripts, to disk, for
`tsc` and oxlint. Its design is [ADR 0002](docs/adr/0002-web-design.md), accepted on 2026-11-26, and the `hangar-web`
skill gives its rules in short.

The page is English only, decided with the maintainer on 2026-11-24. `web/` has no `t()` and no language switch:
Paraglide has one locale, `en`, which its default strategy gives, writing it in the cookie `PARAGLIDE_LOCALE`. A second
locale will keep `setLocale`'s reload of the page, as the React compiler caches what `m.x()` returned. Its words are
written in English in `web/messages/en.json`, Paraglide's catalog (ADR 0002, decision 5, as #214 amended it on
2026-11-27), and `Intl` formats dates and numbers in English. A page's words carry its section's module as their prefix,
the shell's `common_` (#204), and a component's its module's on any page whose route composes it (#188).

The server runs its jobs in its own process, in memory (`crates/server/src/jobs.rs`): a scheduler, its crons read by
the core's `CronSchedule`, and queues of one job at a time. A job takes what it works with from `App`, as a route
does.

### Errors the page shows

The page stays English only, but must take a translation later without the server being reworked. So the server never
builds text for the user alone: what it says to the page is a code and its params, beside their English words.

- **Server.** Every error the page may show is a variant of `hangar_api::ErrorCode`: a stable code
  (`store.unknown_app`), its params (`{ app }`), its status and its English message, written in one place,
  `ErrorCode::message`. A handler returns `ErrorCode::UnknownApp { .. }.into()`, or `Failure::logged(code, &error)` for
  a failure of its own, which logs the cause whole and sends only the code's words. No `Error::new(status, format!(..))`
  of words of its own, and never a command's output, where a URL's credentials or an environment value may be. There are
  two exceptions. One is Docker's complaint about a compose file the editor saves (`editor.compose_rejected`): it is
  about the operator's own file, and the only way to say what to fix in it, so it goes as a param, the app's files named
  by their paths in its folder, a URL's credentials taken out, and the values of `.env.global` and of the server's
  environment too, which an interpolation error echoes. The other is the daemon's refusal of a swarm call
  (`swarm.daemon_refused`), an address it cannot choose, a quorum to keep, a rotated token: it is about the operator's
  own cluster, and in Docker's words alone, so it goes as a param too, a join token and a URL's credentials taken out.
  The daemon's text also goes as data, apart from an error: a node's own state as the daemon reports it, in
  `SwarmView::Error { reason }`, as a container's status, `Up 5 minutes (unhealthy)`, goes as it is. A notification is
  already a key and its params, rendered where it is read. Logs, and the messages the core's errors carry, stay English
  text.
- **Wire.** A problem carries the code as its `type`, `/problems/<code>` relative to the server
  (`/problems/store.unknown_app`), its params as extension members (`"app": "alpha"`), and the code's English message
  as its detail, all written by `From<ErrorCode> for quoll::Error`; a param is named as RFC 9457 names a member, three
  characters at least and none of its own. A wait goes in its header, `Retry-After` on a 429, never in the words. A
  body that holds an error, as a store sync's, carries it whole, a `hangar_api::ErrorDetail`:
  `{ code, params, message }`. `ErrorCode::read(&error)` gives a client of the contract back the code of a problem.
  No code in the detail, no header of Hangar's own, no body written by hand.
- **Web.** `ApiError.detail` reads a problem's code and params into the `ErrorDetail` a body carries. The page says
  why a call failed through `describeError(error)`, and words an `ErrorDetail` through
  `describeErrorDetail(detail)` (`web/src/modules/common/helpers/error-message.ts`): the one place that keys the words
  by the code, typed by the codes of the contract, so that a code without words is a type error, each calling its
  message of `messages/en.json`, which another locale's catalog will word in its language. A code the page does not
  know, from a server newer than it, shows the server's message; a problem of no code, one quoll answers itself, its
  detail. The page's own words are in `messages/en.json` too, in English.

What CI's `rust` job runs, warnings as errors:

```bash
export RUSTFLAGS="-D warnings" RUSTDOCFLAGS="-D warnings"
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo doc --workspace --all-features --no-deps --locked
```

What CI's `web` job runs, with [`cargo quoll`](https://github.com/4thlabs/quoll/blob/v0.17.0/docs/guides/typescript.md)
installed at the tag of the quoll the contract uses:

```bash
npm ci --prefix web
cargo quoll build      # the document, orval's TypeScript, then tsc and vite build in web/
npm run lint --prefix web   # oxlint's type-aware rules, on orval's TypeScript
npm test --prefix web
```

The root's `ci` job runs `npm run format:check`, Prettier on the whole repository, and `npm run lint`, ESLint on
`web/src`, warnings as errors.

A change to the contract rewrites its snapshot: `SNAPSHOT=overwrite cargo test -p hangar-api --test openapi`, and
the diff is reviewed. A change to a route the MCP endpoint serves as a tool, `/mcp`, rewrites its tools' snapshot too:
`SNAPSHOT=overwrite cargo test -p hangar-server --test mcp`. The tools are chosen in `router()`
(`crates/server/src/app.rs`): a new route of a listed group becomes a tool, and a new group none until it is listed.

`cargo run -p hangar-cli -- <args>` runs the binary, and `cargo quoll dev` the server, orval and Vite. The Docker
image builds the server and the binary in its `server` stage, on Alpine, the
contract's document in its `contract` stage and the page from it in its `page` stage, and ships `hangar-server`,
`/usr/local/bin/hangar` and the page in `/app/web`. CI's `image-check` job builds the image on every run. CI's `cli`
job builds the binary static for the host, x86_64 and aarch64 musl, and a `v*` tag attaches it to its release. A build
given `HANGAR_VERSION`, the tag, prints it for `--version`, its `v` left out; any other prints the workspace's version
with `-dev`.

## Skills

The agents' skills are in `.claude/skills/`, a link to `.agents/skills/`, so that every worktree has them. For
`web/`, load them before writing or reviewing its code:

- **`hangar-web`**, this project's: ADR 0002's rules in short, with one example per layer. It comes first.
- **`react-query`**: TkDodo's guides to TanStack Query, vendored from `umxr/react-query-skills`.
- **`vercel-react-best-practices`** and **`vercel-composition-patterns`**: React's performance rules and its
  composition patterns, vendored from `vercel-labs/agent-skills`.
- **TanStack Router's own skills**, which ship in its npm packages and are read with TanStack Intent, a dev dependency
  of `web/` pinned to an exact version. `intent.skills` in `web/package.json` lists the packages it shows. From
  `web/`, after `npm ci`:

  ```bash
  npm exec --no -- intent list
  npm exec --no -- intent load @tanstack/router-core#router-core/data-loading
  ```

  TanStack Query 5.108 ships none: its skill is `react-query`.

Each vendored folder is the upstream folder byte for byte, at the commit its `SOURCE.md` gives, with its license. To
update one, copy the folder again from a newer commit and change its `SOURCE.md`; never edit it in place. The
coding-team plugin's `lang-typescript` stays the language's skill, and nothing of it is copied here.

What of the third-party skills does not apply here:

- **React's compiler is on.** The rules of manual memoization are not followed: `rerender-memo`,
  `rerender-memo-with-default-value`, `rerender-simple-expression-in-memo`, and any advice to add `useMemo`,
  `useCallback` or `memo`. The compiler memoizes, and a hand-written one only adds noise.
- **The page is an SPA, with no RSC and no SSR.** The `server-*` rules, `async-api-routes`, the `rendering-hydration-*`
  rules, and everything about Next.js, Remix or server components do not apply. `client-swr-dedup` does not either:
  the page's cache is TanStack Query.
- **Where a third-party skill and ADR 0002 disagree, the ADR wins.** For example: no global toast on every failure,
  against `error-global-callbacks`; a form submits with `mutateAsync` inside TanStack Form's `onSubmit`, against
  `mutation-prefer-mutate`; optimistic updates only by the ADR's rule (decision 12), narrower than
  `mutation-optimistic-when`.
