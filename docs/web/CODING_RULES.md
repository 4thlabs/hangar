# Web coding rules

The Rust server's page is in `web/`: a Vite SPA in TypeScript 7, React with its compiler, TanStack Router and Query
on the hooks orval writes from the server's contract. Its design is [ADR 0002](../adr/0002-web-design.md): the layers,
where each kind of state lives, the streams, the errors, the forms and the tests against the API. This file does not
repeat it. The `hangar-web` skill gives the ADR in short.

The coding-team plugin's `lang-typescript` skill is the generic base: naming, the Handbook's rules, the traps. This
file says what Hangar adds to it or decides. Where the two differ, this file wins, and the ADR wins over both.

## Tooling

- **TypeScript 7**, `web/tsconfig.json`: `strict`, `noUncheckedIndexedAccess`, `exactOptionalPropertyTypes` and
  `verbatimModuleSyntax`. `npm run typecheck --prefix web` passes.
- **Prettier**, the root's config, which also sorts the imports. `npm run format` writes it, `npm run format:check`
  checks it.
- **ESLint**, the root's `eslint.config.js`, on Babel's parser: typescript-eslint refuses TypeScript 7. It holds the
  rules that need no types:
  - the blank lines of [Readability](#readability), which Prettier cannot add;
  - `eslint-plugin-react-hooks`, its `recommended-latest` set: the rules of hooks, `exhaustive-deps`, and the React
    compiler's rules (`purity`, `refs`, `set-state-in-effect`, `immutability`...);
  - core rules: `curly`, `eqeqeq` (`== null` allowed), `no-console` (`warn` and `error` allowed),
    `no-implicit-coercion`, `no-param-reassign` and `prefer-const`.

  `npm run lint` at the root runs it on `web/src`, warnings as errors, and `npm run lint:fix` fixes what it can.

- **oxlint**, `web/.oxlintrc.json`, pinned with its `oxlint-tsgolint`. Its type-aware mode runs on typescript-go, the
  compiler of TypeScript 7. It holds its `correctness` category, with the type-aware rules in it (`no-base-to-string`,
  `no-redundant-type-constituents`...), and the rules that read types: `no-floating-promises`, `no-misused-promises`,
  `await-thenable`, `no-explicit-any`, `no-unnecessary-type-assertion`, `prefer-promise-reject-errors` and
  `switch-exhaustiveness-check`. It also holds `no-unused-vars`, since the core rule on Babel sees neither a name used
  in JSX nor one used only as a type, and `unbound-method`, as a method passed by reference loses its `this`.
  `npm run lint --prefix web` runs it, warnings as errors. It needs orval's `generated.ts`, so it runs after
  `cargo quoll gen`: CI's `web` job runs it after `cargo quoll build`. Its script writes the router's
  `routeTree.gen.ts` first.
- One rule, one tool: a rule is in ESLint or in oxlint, never in both.
- A rule is turned off only on the line that needs it, with its reason, in the comment of the tool that runs it. Never
  for a whole file.
  - An ESLint rule: `// eslint-disable-next-line react-hooks/purity -- <why>`.
  - An oxlint rule: `// oxlint-disable-next-line typescript/no-floating-promises -- <why>`. ESLint ignores that
    comment. An `eslint-disable` comment would silence oxlint too, but ESLint then fails on a rule it does not
    define.
- The ADR's own rules come with the PRs that make the code pass them (decision 10), in ESLint's core rules:
  - rule 1, `no-restricted-syntax`, on `web/src`: no class made only of static members;
  - rule 4, `no-restricted-imports`, on a module's `helpers/` (`modules/*/helpers/**`, tests excepted): no React and
    no package of React's (`react-*`, `lucide-react`, `@base-ui/`, each with its subpaths), no `@tanstack/`, from
    `#libs/api` only the names that start with a capital (its types, enums and `ApiError`: orval's hooks, fetchers and
    keys and the transport's functions start with a lowercase letter), and only types from `api/`, `hooks/`,
    `components/` or `ui/`, by `#modules/...` or `./`; and `no-restricted-syntax`, on the same files, refuses an
    `import()` of those folders. Paraglide's `m`, from `#paraglide/messages.js`, is allowed (#214);
  - #207's isolation, `no-restricted-imports` on each `modules/<a>/`, its blocks written from the folders of
    `web/src/modules`: no `#...` import but `#libs/`, `#paraglide/`, `#modules/common/` and `#modules/<a>/` (`#mock/`
    too in a test),
    so no other module, no `#routes/` and none of the wiring, and no `..` segment anywhere (`../`, `./../`,
    `#modules/a/../b/`), so that every import names its module; `no-restricted-syntax` does the same for `import()`,
    of a string or of a template with no expression;
  - #207's loose files, `no-restricted-syntax` on `modules/*.{ts,tsx}`: no file directly under `modules/`, which is in
    no module. A file directly under a module is allowed since #220, for what several of its levels use, as the
    widgets' registry;
  - #214's catalog, `no-restricted-imports` on every file of `web/src`: no import of `messages/en.json`, whose ids
    `tsc` does not check, so that the words are read through `m`;
  - rule 2, `no-restricted-imports` on `modules/`, `routes/` and the wiring at `src/`: no name of `#libs/api` that
    starts with `use` and a capital, orval's hooks, so that a component calls `useQuery` and `useMutation` on its
    module's `api/` options; and no `..` segment in `routes/` and the wiring either;
  - rule 3, `no-restricted-imports` on a module's `api/` (`modules/*/api/**`, tests excepted): no React and no package
    of React's, nothing of a module's `hooks/`, `components/` or `ui/`; and `no-restricted-syntax` refuses an
    `import()` of those folders.

## Language

- **No `any`.** A value whose type is not known is `unknown`, narrowed before use.
- **No cast where the type can be narrowed.** Narrow with `typeof`, `in`, a type guard, `satisfies`, or a generic
  parameter where the API takes one: `screen.getByRole<HTMLButtonElement>("button")`, not
  `screen.getByRole("button") as HTMLButtonElement`. `as const` is no cast. A cast the checker cannot prove says why
  in a comment.
- **The boundary.** What the server sends is typed by the contract, through orval: never cast it to something else.
  What comes from elsewhere (`JSON.parse`, a cookie, storage, the URL, an `EventSource` frame) is `unknown` until a
  check reads it.
- **No non-null `!` on input.** A value from the server, the URL, the user or storage is narrowed, with its missing
  case handled. `!` is for what the code itself guarantees, as an index it just found.
- **Errors are typed and never swallowed.**
  - Throw `Error` or a subclass (`ApiError`). TanStack Router's `throw redirect(...)` is the one other thing thrown,
    as its API asks.
  - A `catch` narrows its `unknown` before reading it. It shows the failure (`describeError`, a form's
    error), logs it with `console.error` and what was being done, or throws it again. Never an empty `catch`.
- **Every promise is awaited, returned, or its rejection handled.** An async event handler catches its own failures
  and is passed as `event => void handleSubmit(event)`: `void` says that nothing waits for it, and the handler is
  where the failure goes. No `array.forEach(async ...)`.
- **A `switch` on a union writes every case.** A `default` does not stand for the ones left out, so that a value
  added to the union is a lint error at each `switch` on it. A lookup table typed `Record<Union, ...>` does the same
  for a value per case.
- **Modules.** ES modules, named exports. A default export only where a tool loads the file by it (`vite.config.ts`).
  `import type` for an import used only as a type, which `verbatimModuleSyntax` enforces.

## Modules and classes

As decided with ADR 0002 (decision 7), reversing the "Classes" section of AGENTS.md for `web/`:

- **What has no state is module functions and consts**: `filterProjects`, `describeSync`, `parseSettingsTab`. A
  function's name carries its context. There is no class made only of static members: lint rule 1 holds it.
- **What has state or dependencies is a class**, created with `new`, its dependencies as constructor arguments:
  `new Session(queryClient)`. Its one instance is created in `createPage`, and a test builds its own with `new`,
  with no module mock.
- **A helper of one hook that needs the hook's values is a closure of the hook**, not a class. One that several of
  its effects call is a module function beside it, taking what it needs (`changeNotifications(queryClient, change)`),
  rather than a closure each effect would list, which `exhaustive-deps` asks to wrap in a `useCallback`.
- `static` stays only for a real factory or constant of a class that has instances: `Preferences.fromCookies`,
  `WidgetIcon.dashboard`.
- `ApiError extends Error` and the test doubles with instances are classes as before.
- The layers, what each may import, and where the code of a page goes are the ADR's decision 1.

## Words

The page is English only, and its words are [Paraglide JS](https://paraglidejs.com) 3's, in its typical Vite setup
with its defaults (ADR 0002, decision 5, as #214 amended it on 2026-11-27):

```
web/
  project.inlang/settings.json         base locale en, locales [en], the message format plugin from node_modules
  project.inlang/paraglide.config.ts   Paraglide's options: outdir alone, which its Vite plugin has no default for
  messages/en.json                     every message, flat
  src/paraglide/                       what Paraglide compiles: generated and gitignored, like orval's generated.ts
```

`@inlang/paraglide-js` and `@inlang/plugin-message-format` are pinned exactly in `web/package.json`. `paraglide-js
init` writes the jsDelivr URL; Hangar loads the plugin from `node_modules`, pinned by the lockfile, so that builds work
offline, in CI and locally.

- **Ids.** `<module>_<group>_<message>`, in `snake_case`: the module whose pages show the words, one group, then the
  message, as `apps_logs_button`, `settings_install_running` and `common_shell_home_link`. A group or a message
  may take several words (`apps_totals_running_containers`, `widgets_docker_general_stats_title`). No group nests in
  another: a message of `list` and `totals` is in `totals`. A message with no group of its own gets one
  (`common_actions_retry`). The module's prefix keeps #204's ownership: the shell's words
  are `common_`, a page's those of its section's module, and a component's those of its module, on any page whose route
  composes it (#188).
- **Calls.** `import { m } from "#paraglide/messages.js"`, then `m.apps_list_title()`, where the words are shown. No
  alias of a group (`const words = …`), and no call at a module's top level, whose `const` would keep the words of the
  locale it was loaded in: a table holds `m`'s functions, called where they are read. No `m[key]()`: `tsc` refuses a
  string key (TS7053), and the bundle would keep every message.
- **Params.** A message that interpolates takes one params object: `m.apps_list_selected({ count })`. No message is
  built from another message's words: each says its whole text, as `apps_list_selected` says "1 app selected" on its
  own, and each outcome of a compose command, "jellyfin was updated from its registry and recreated.", is a flat
  message of its own, `common_compose_outcome_pulled_recreated`, picked from a table by the command's case
  (`commonLabels.outcomes[composeCase(action)]`). The words stay plain functions, whatever library writes them: no
  message has a selector but a plural's (#220). A standalone label, a name or a whole sentence may
  be a param, as a confirmation's `{ label, subject }`. A list of names is joined by the caller with
  `Intl.ListFormat`, as `store.batch_running`'s apps.
- **Plurals.** A message that counts takes the number, and its forms are Paraglide's variants on it. No caller picks a
  form:

  ```json
  "apps_detail_services": [
    {
      "declarations": ["input count", "local countPlural = count: plural"],
      "selectors": ["countPlural"],
      "match": { "countPlural=one": "{count} service", "countPlural=other": "{count} services" }
    }
  ]
  ```

  A form English gives 0 apart takes an exact variant before the plural ones (`common_compose_down_description`:
  `local countExact = count`, then `"countExact=0, countPlural=*"`). A number grouped as `formatInteger` groups it is
  `{count: number maximumFractionDigits=0}`.

- **Labels.** The labels of an enum are a table of `m`'s functions, one file per module in its `helpers/`,
  `<module>-labels.ts`, typed by the contract so that a new value is a type error:
  `appsLabels.status[status]()`, `satisfies Record<ProjectStatus, () => string>`. The tables keyed by a code keep
  their place and call `m`: `describeError` by `ErrorCode`, `describeNotification` by key, `upFlagSpecs`. A widget's
  words are its entry's, in its card's file, and `widgets`, in `modules/widgets/widgets-registry.ts`, is the table of
  the entries by `WidgetType` (#220): its titles left `widgets-labels.ts`.
- **Types.** `tsc` refuses an id `en.json` does not have, a param a message does not take, and a missing one. A param
  is `NonNullable<unknown>`, a plural's count too: `null` is refused, but a string where a count is meant compiles, so
  the caller's types are the check.
- **Adding a message.** Write it in `messages/en.json`, beside its module's, then call `m.<id>()`. The Vite plugin
  compiles the file in `vite` and the tests, again as it changes; `npm run typecheck --prefix web`, `lint` and `build`
  compile it first with `paraglide-js compile`, so that `tsc` reads its types.
- **Paraglide's options** are its defaults, and none is written at its default value. `paraglide.config.ts`, read by
  the CLI and the Vite plugin, holds `outdir` alone: the CLI defaults it to `./src/paraglide`, the Vite plugin requires
  it. In Vite (the dev server, the build and the tests) the messages are virtual modules: only the entries of
  `src/paraglide/` and their declarations are on disk, and a chunk holds only the messages it calls. The CLI writes
  every message to disk instead, for `tsc` and oxlint, with the same types. The default strategy (`cookie`,
  `globalVariable`, `baseLocale`) gives `en`, and the first message called writes the cookie `PARAGLIDE_LOCALE=en`.
  Prettier, ESLint and oxlint ignore `src/paraglide/`.
- **An empty catalog fails the build.** A plugin Paraglide cannot load (a wrong path, or a URL with no network) makes
  it warn, compile no message and exit 0; `npm run build` then fails at its `tsc`, before `vite build`, on every import
  of `m` (TS2305).
- **A second locale, later**, keeps `setLocale`'s default, a reload of the page: the React compiler caches what
  `m.x()` returned in each component, which a locale changed in place would leave stale.

## React

- **The compiler is on** (`babel-plugin-react-compiler`, through `vite.config.ts`, in the build and in the tests). It
  memoizes every component and hook. There is no `useMemo`, `useCallback` or `memo` written for speed: they only
  add noise.
- **Its rules are errors.** A component that breaks one is compiled wrong, or not at all, so the lint rule is fixed,
  not turned off:
  - Render is pure. No `Math.random()` or ref read during render.
  - **No function called during render reads the clock**, the component's own code or a helper it calls. The
    compiler keeps what a call returned for as long as its arguments stay the same: a time written from a clock read
    in render stops moving. A function that writes a time relative to now takes `now` as a required argument, as
    `relativeTime(at, now)`, with no `Date.now()` default. A component passes it `useNow()`
    (`common/hooks/use-now.ts`), the clock as state, read again every 15 seconds; a test or code outside React passes
    an explicit time. One `useNow()` for a card or a list, handed to its rows, not one per row.
  - An effect synchronizes with something outside React. It does not set state in its body: state that starts over
    when an input changes is reset during render, by comparing with the input it was for (as `use-log-events.ts`
    does), or by a `key` on the component.
- **The rules of hooks hold.** A hook is called at the top level of a component or a hook, in the same order at each
  render: never in a condition, a loop, a callback or after an early return.
- **An effect lists what it reads** (`exhaustive-deps`). A handler it calls without reconnecting when the handler
  changes is a `useEffectEvent`.
- **A card's read sits above its region.** The component that renders a card or a widget calls `useQuery` and shows
  it through `QueryRegion`; a card that reads nothing sits in a `RenderRegion` (ADR 0002, decision 4, as #203 amended
  it). No `useSuspenseQuery` and no `throwOnError` in a card: a reader that throws to a boundary is unmounted with its
  observer, and the card no longer comes back on an invalidation or a focus.
- One tree, never one per breakpoint: AGENTS.md's "Responsive layouts".

## The dashboard

The server knows the services, the page the widgets (#220):

- **A route of a service makes no display choice.** `GET /services/<service>/{widget}` gives what its service says,
  one part per call of it. How many, in which order, which of them, a count or a join, is the card's: a helper of
  `modules/widgets/helpers/`, `<service>-view.ts`, tested by vitest.
- **A card reads what it shows** through `ServiceWidget`, its read a constant `as const satisfies` its service's
  params. A limit the card chooses is that constant, which the dashboard's test pins.
- **A read holds booleans and limits only.** What names data, a user, the symbols, the repositories, comes from
  `hangar.yml`, never from the page.
- **A widget on known parts adds no route and no service type.** It is its options in the core's `WidgetKind`, its
  `WidgetType`, its arm of `Declared::of`, and on the page its card's file, which writes its entry with
  `defineWidget`, and its line in `modules/widgets/widgets-registry.ts`.

## Readability

Moved here from AGENTS.md, for `web/`. Write code for the next human reader.
Clarity beats cleverness and brevity.

- Follow the project first: match existing conventions, naming, structure and tooling; run the formatter and linter
  before finishing.
- Names: say what and why (`elapsedDays`, `isEligibleForRefund`). No `data`, `tmp`, `util`, `manager`, invented
  abbreviations, or misleading names. One word per concept. The context is said once: a module function carries it
  in its name (`describeError`), a class member in its class and the method the action (`session.require()`, not
  `session.requireSession()`).
- Functions: small, one job, one level of abstraction; ≤ 3–4 parameters; no boolean flags that switch behavior.
- Control flow: early returns, nesting ≤ 3, complex conditions extracted into named variables. No nested ternaries
  or clever one-liners. Every `if`, `else` and loop body is a braced block on its own lines, even a lone `return`
  (`curly`).
- Blank lines: one after a multi-line statement, after a group of declarations, and before a `return` that is not
  alone in its block. `npm run lint:fix` applies them; Prettier sorts the imports.
- Structure: put code where a newcomer would look for it; no god files or growing `utils`; dependencies flow one
  way.
- Duplication: one place per rule or constant, but no premature abstraction; a little repetition beats a helper full
  of options.
- Comments: explain why, never what. No commented-out code, no stale comments, no TODO without context. Document
  public APIs: every export has a JSDoc comment with a one-line summary.
- Data: explicit types and shapes; named constants instead of magic numbers or strings.
- Formats: a format of a size, a time or a missing value is `libs/format`'s (`bytes`, in binary units, `dateTime`,
  `shortDateTime`, `missingValue`). A module's helper only wraps it.
- Errors: never swallow them; add context; keep the happy path readable.
- Scope: change only what the task needs; keep refactors separate from behavior changes.

## Tests

- Vitest, with happy-dom and Testing Library. A test sits next to its code, as `name.test.ts` or `name.test.tsx`.
- A test's name says the behavior it checks: "reads the log again from its tail on Reconnect", not "reconnect
  works".
- Its setup is visible in the test: what the server answers, the clock, the route. A shared fixture is a plain value
  or a function the test calls, not a `beforeEach` that hides what the test depends on.
- The domain's `helpers/` are tested directly, without rendering. A page's tests sit beside its route file
  (`routes/_app/apps/index.test.tsx`), which the route generator ignores (`routeFileIgnorePattern` in `tsr.config.json`).
- The API is answered at the network, by orval's MSW handlers (`#libs/api/mock`), as the ADR's decision 13 says. One
  msw server, `network` in `mock/network.ts`, answers what the shell calls on every page; a test adds what its page
  calls with `network.use(...)`, and its handlers win. `mock/setup.ts` starts it for every test file. A call of the
  global `fetch`, the only calls checked, that no handler in place matched when the page made it fails the first
  check after it is made: its test's, even when the page caught it, made it on the test's last line or aborted it on
  unmount; else the next test's; else the file's. msw's `"error"` alone only rejects the call (ADR 0002, decision 13,
  as #205 amended it). A test adds its handlers before the page calls them.
- A refusal is thrown from the handler: `problem(status, detail)`, or `coded(status, error)` for one of Hangar's codes,
  typed by the contract. An `Events` route is `feed<T>(path)`, on msw's `sse()`, or `events(items)` as the body of
  orval's handler for a stream that ends. One read with a `POST` that does not end, as the follow stream, is
  `postedFeed<T>(path, opening)`, which sends `opening(body)` as each stream opens: the shell's defaults answer the
  follow stream with the state of each value its body names, as the server does, each Docker value at `mockVersion`,
  which the reads of `versioned(value)` hold, so the page compares each, and nothing of a card, whose read holds none.
  A test that drives it adds `followFeed(stateOf?)`, waits for the opening it means with `followed(follow, opens)`, and
  sends with `tell(follow, ...changes)`. `countCalls()` counts what the page called.
- `FakeEventSource` (`mock/page.tsx`, put in place by `stubEventSource()`) is only for a test that drives a lost stream
  and its reconnection.
- The clock is the fake timers' (`vi.useFakeTimers({ now })`), not a prop added for the test.
- A fixed bug gets the test that fails without its fix.
