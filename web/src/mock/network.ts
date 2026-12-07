import {
  http,
  isCommonAssetRequest,
  RequestHandler,
  sse,
  type AnyHandler,
  type PathParams,
  type ServerSentEventResolverExtras,
} from "msw";
import { setupServer } from "msw/node";
import { onTestFinished } from "vitest";
import type { Change, ErrorDetail, ShownCardOutput, ShownVersion } from "#libs/api";
import {
  getAuthOptionsMockHandler,
  getAuthSessionMockHandler,
  getNotificationsListMockHandler,
  getStoreAppsMockHandler,
} from "#libs/api/mock";
import { followedShown, shownCard, type Shown, type Told } from "#modules/common/api/follow-queries.ts";

/** The version the tests' server keeps of each value it serves, unless a test says another. */
export const mockVersion = "v1";

/**
 * What a read of the tests' server is built from by default: each Docker value, the batches and the swarm, at
 * `mockVersion`, as its follow stream tells them by default. A read lists them all, whatever its route: the page looks
 * up only the value it compares. None of a card, which its read names, and which no default knows.
 */
const mockVersions: ShownVersion[] = followedShown({ swarm: true }).flatMap((shown): ShownVersion[] =>
  shown.kind === "card" ? [] : [{ ...shown, version: mockVersion }],
);

/**
 * The answer of a read a follow stream tells the changes of, for orval's handler of its route: `value`, built from the
 * values `versions` names, `mockVersions` by default. A resolver returns it, or `.then(versioned)` on its promise. A
 * read that holds no version of a value differs from any version the stream tells of it, and is read again.
 */
export function versioned<T>(
  value: T,
  versions: ShownVersion[] = mockVersions,
): { value: T; versions: ShownVersion[] } {
  return { value, versions };
}

/** The signed-in user of the pages under test. */
export const ana = { name: "Ana Lima", email: "ana@example.com" };

/**
 * What the shell calls on every page: a signed-in session, no provider to sign in with, an empty bell, and its stream,
 * which stays open and sends nothing, the follow stream, which sends the state of each value as it opens, then
 * nothing, and a store with no app, which the search palette's preload reads.
 */
const shell = [
  getAuthSessionMockHandler(ana),
  getAuthOptionsMockHandler({ oidc: false }),
  getNotificationsListMockHandler({ epoch: "first", notifications: [] }),
  sse("*/api/notifications/events", () => {}),
  followFeed().handler,
  getStoreAppsMockHandler({ apps: [], counts: { installed: 0, available: 0 } }),
];

/**
 * The server the tests' calls reach, at the network: `shell`, and what a test adds with `network.use(...)`, from orval's
 * handlers in `#libs/api/mock`, until the test ends. A call of the global `fetch` that no handler in place matches fails
 * the first check after it is made (`setup.ts`), through `trackedFetch` and `unhandledCalls`: only `fetch` is checked.
 */
export const network = setupServer(...shell);

/**
 * The calls the page made since the last check: each one no handler in place matched, as `METHOD /path?query`, else
 * `null`. None rejects.
 */
const calls: Promise<string | null>[] = [];

/**
 * Whether no handler of `handlers` matches `request`, as msw picks one: by each handler's own `test`, msw's public
 * check of a request against a handler, quiet as msw's own lookup is not, so that an `sse()` handler logs nothing. A
 * request `bypass()` marked goes past msw, and a common asset (a font, an image) is let through by msw's `"error"`:
 * neither fails a test. The one rule of msw's left out is `{ once: true }`, which no test uses.
 *
 * @returns The call, `METHOD /path?query`, when no handler matches it, or with the error of a handler whose check
 *   threw; else `null`. It never rejects.
 */
async function unmatched(request: Request, handlers: readonly AnyHandler[]): Promise<string | null> {
  const url = new URL(request.url);
  const call = `${request.method} ${url.pathname}${url.search}`;
  const isBypassed = request.headers.get("accept")?.includes("msw/passthrough") === true;

  if (isBypassed || isCommonAssetRequest(request)) {
    return null;
  }

  try {
    for (const handler of handlers) {
      if (handler instanceof RequestHandler && (await handler.test({ request, resolutionContext: { quiet: true } }))) {
        return null;
      }
    }
  } catch (error) {
    return `${call} (a handler's check of it threw: ${String(error)})`;
  }

  return call;
}

/**
 * `fetch`, each of whose calls is checked against the handlers in place at the moment the page makes it, before
 * anything can abort it or msw sees it: the check needs no network, and `unhandledCalls` awaits it.
 *
 * The handlers checked are those in place then, not when msw answers: a call made before the test adds its handler with
 * `network.use` is answered by msw but fails the check; and a call made on the test's last line to a handler the test
 * added passes the check, then, as `resetHandlers` ran meanwhile, gets msw's own error, printed under the next test.
 */
export function trackedFetch(fetch: typeof globalThis.fetch): typeof globalThis.fetch {
  return (input, init) => {
    let request: Request;

    try {
      request = new Request(input, init);
    } catch {
      // No request can be made of it: `fetch` rejects it, and nothing reaches a handler.
      return fetch(input, init);
    }

    // The check reads a copy, so that a handler that reads the body cannot lock the one sent.
    calls.push(unmatched(request.clone(), network.listHandlers()));

    return fetch(request);
  };
}

/**
 * The calls made since the last time that no handler in place matched, as `METHOD /path?query`, which are then
 * forgotten.
 */
export async function unhandledCalls(): Promise<string[]> {
  const checked = await Promise.all(calls.splice(0));

  return checked.filter(call => call !== null);
}

/** A problem of `status`, as the server answers an error, with `detail`: thrown from a handler, which sends it. */
export function problem(status: number, detail: string): Response {
  const body = { type: "about:blank", title: "Error", status, detail };

  return Response.json(body, { status, headers: { "Content-Type": "application/problem+json" } });
}

/**
 * The problem of one of Hangar's errors, as the server answers it: its code as the type, its params as members, its
 * English message as the detail. Typed by the contract, so a code or a param it does not have is a type error.
 */
export function coded(status: number, error: ErrorDetail): Response {
  const params = "params" in error ? error.params : {};
  const body = { type: `/problems/${error.code}`, title: "Error", status, detail: error.message, ...params };

  return Response.json(body, { status, headers: { "Content-Type": "application/problem+json" } });
}

/** A 401 problem, as the server answers a call without a session. */
export function unauthorized(): Response {
  return problem(401, "no session");
}

/**
 * Counts the calls the page makes from now to the end of the test, by `METHOD /path`, the query left out:
 * `calls("GET /api/docker/overview")`.
 */
export function countCalls(): (call: string) => number {
  const made: string[] = [];

  const listener = ({ request }: { request: Request }) => {
    made.push(`${request.method} ${new URL(request.url).pathname}`);
  };

  network.events.on("request:start", listener);
  onTestFinished(() => network.events.removeListener("request:start", listener));

  return call => made.filter(found => found === call).length;
}

/**
 * An `Events` route at `path`, as msw's `sse()`: orval's handler for one answers a word of text. Each stream the page
 * opens stays open, and opens once `opened` resolves, at once without it; the test sends items on the last one.
 *
 * @returns Its `handler`, for `network.use`, the URLs the page opened it at, with their query, and `send(item)`.
 */
export function feed<T>(path: string, opened: Promise<void> = Promise.resolve()) {
  type Client = ServerSentEventResolverExtras<{ message: string }, PathParams>["client"];

  const clients: Client[] = [];
  const urls: string[] = [];

  const handler = sse<{ message: string }>(`*${path}`, async ({ client, request }) => {
    const url = new URL(request.url);

    urls.push(`${url.pathname}${url.search}`);
    await opened;
    clients.push(client);
    // quoll's server sends an empty comment with the head, which msw's client cannot write: the head would wait for
    // the first item, and the page would not see the stream open. A `retry` field, which dispatches nothing, goes
    // instead, at `EventSource`'s usual wait.
    client.send({ retry: 3_000 });
  });

  return {
    handler,
    urls,
    /** Sends `item` on the last stream the page opened, as its JSON; throws when it opened none. */
    send(item: T) {
      const client = clients.at(-1);

      if (client === undefined) {
        throw new Error(`the page opened no stream of ${path}`);
      }

      // As JSON, as the server sends every item: msw writes a string as it is, and the page would read `overview`
      // where the server sends `"overview"`.
      client.send({ data: JSON.stringify(item) });
    },
  };
}

/** The head of a stream of server-sent events. */
const eventStreamHeaders = { "Content-Type": "text/event-stream" };

const encoder = new TextEncoder();

/**
 * A stream of server-sent events that stays open, as the server's: it opens with an empty comment, as the server sends
 * with the head, and `send` writes each item as the JSON `data` of an event, until `end` or the page closes it.
 */
function openStream() {
  let controller: ReadableStreamDefaultController<Uint8Array> | undefined;
  let isOpen = true;

  const body = new ReadableStream<Uint8Array>({
    start(started) {
      controller = started;
      started.enqueue(encoder.encode(":\n\n"));
    },
    cancel() {
      isOpen = false;
    },
  });

  return {
    body,
    /** Whether the page still reads it, and the test did not end it. */
    isOpen: () => isOpen,
    send(item: unknown) {
      controller?.enqueue(encoder.encode(`data: ${JSON.stringify(item)}\n\n`));
    },
    end() {
      isOpen = false;
      controller?.close();
    },
  };
}

/**
 * An `Events` route at `path` that the page reads with a `POST`, as the follow stream: msw's `sse()` answers a `GET`
 * alone. Each stream the page opens sends first what `opening` gives of its body, then stays open until the page
 * closes it or the test ends it; the test sends items on the last one.
 *
 * @returns Its `handler`, for `network.use`, the bodies the page opened it with, parsed, how many of its streams are
 *   open, `send(item)` and `end()`.
 */
export function postedFeed<T>(path: string, opening: (body: unknown) => readonly T[] = () => []) {
  const streams: ReturnType<typeof openStream>[] = [];
  const bodies: unknown[] = [];

  const handler = http.post(`*${path}`, async ({ request }) => {
    const body: unknown = await request.json();
    const stream = openStream();

    bodies.push(body);
    streams.push(stream);

    for (const item of opening(body)) {
      stream.send(item);
    }

    return new Response(stream.body, { headers: eventStreamHeaders });
  });

  /** The last stream the page opened, which the test drives; throws when it opened none. */
  const last = () => {
    const stream = streams.at(-1);

    if (stream === undefined) {
      throw new Error(`the page opened no stream of ${path}`);
    }

    return stream;
  };

  return {
    handler,
    bodies,
    /** How many of the streams the page opened are open still. */
    open: () => streams.filter(stream => stream.isOpen()).length,
    /**
     * Whether the last stream the page opened is open still: one it replaced before its answer came may count as open,
     * as msw tells its handler nothing of an aborted call.
     */
    isLastOpen: () => streams.at(-1)?.isOpen() ?? false,
    /** Sends `item` on the last stream the page opened, as its JSON, as the server sends every item. */
    send: (item: T) => last().send(item),
    /** Ends the last stream the page opened, as a server that stops does. */
    end: () => last().end(),
  };
}

/**
 * What the tests' server tells of each value as a follow stream opens, unless a test says otherwise: each Docker value,
 * the batches and the swarm served at `mockVersion`, which the reads of `versioned` hold, so that the page compares
 * each and reads none again. Nothing yet of a card, whose read holds no version: a test that follows one says its
 * state.
 */
function servedState(shown: Shown): Told | undefined {
  return shown.kind === "card" ? undefined : { failing: false, version: mockVersion };
}

/**
 * The page's follow stream, `POST /api/follow`, which the test tells changes on, as the server does. Each stream opens
 * as the server's does, with the state of each value it follows that `stateOf` gives, `servedState` by default: the
 * Docker values and the batches, the swarm when its body asks, and each card it names.
 */
export function followFeed(stateOf: (shown: Shown) => Told | undefined = servedState) {
  return postedFeed<Change>("/api/follow", body => followedState(body, stateOf));
}

/** The state the server tells first on a follow stream opened with `body`, of each value `stateOf` gives one of. */
function followedState(body: unknown, stateOf: (shown: Shown) => Told | undefined): Change[] {
  const swarm = typeof body === "object" && body !== null && "swarm" in body && body.swarm === true;

  const cards =
    typeof body === "object" && body !== null && "cards" in body && Array.isArray(body.cards)
      ? body.cards.filter(isShownCard)
      : [];

  return [
    ...followedShown({ swarm }).flatMap((shown): Change[] => {
      const told = shown.kind === "card" ? undefined : stateOf(shown);

      return shown.kind === "card" || told === undefined ? [] : [{ ...shown, ...told }];
    }),
    ...cards.flatMap((card): Change[] => {
      const told = stateOf(shownCard(card));

      return told === undefined ? [] : [{ kind: "card", ...card, ...told }];
    }),
  ];
}

/**
 * Whether a card a follow body names is one: its service, its widget and its read. The page's cards name each part of
 * their read, as the server writes it back.
 */
function isShownCard(card: unknown): card is ShownCardOutput {
  return (
    typeof card === "object" &&
    card !== null &&
    "service" in card &&
    typeof card.service === "string" &&
    "widget" in card &&
    typeof card.widget === "string" &&
    "read" in card &&
    typeof card.read === "object"
  );
}

/** A follow stream the test drives. */
export type FollowFeed = ReturnType<typeof followFeed>;

/**
 * The body of an `Events` route that ends, for orval's handler of it: an empty comment, as the server opens with, then
 * each item as the JSON `data` of an event, as `getDockerLogsMockHandler(events(lines))`.
 */
export function events<T>(items: readonly T[]): string {
  return `:\n\n${items.map(item => `data: ${JSON.stringify(item)}\n\n`).join("")}`;
}
