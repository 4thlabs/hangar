import { ApiError } from "./api-fetch.ts";
import { isUnauthorized } from "./create-query-client.ts";
import type { Problem } from "./generated.ts";

/** What a reader of an `Events` route is told. */
export type EventHandlers<T> = {
  /** Each event's data, parsed. */
  onItem: (item: T) => void;
  /** The stream is open, at first or again: what changed before it is not in it. */
  onOpen?: () => void;
  /** The stream ended without being asked to: the error of a failure, or nothing when the server ended it. */
  onEnd?: (error?: unknown) => void;
};

/** What a follower of a stream kept open is told. */
export type KeptHandlers<T> = {
  /** Each event's data, parsed. */
  onItem: (item: T) => void;
  /** The stream is open, at first or again: what changed before it is not in it. */
  onOpen?: () => void;
  /** The stream was lost: it is connected again, and `onOpen` told once it is. */
  onDown?: () => void;
  /**
   * The server refused a stream read with a `request` with a 401, the session gone: it is not connected again. An
   * `EventSource` says no status, so a stream without one is connected again whatever refused it.
   */
  onUnauthorized?: () => void;
  /**
   * The server refused a stream read with a `request` with another 4xx than a 401, a 408 or a 429, as a body it does
   * not take, which the same request would get again: this does not connect it again.
   */
  onRefused?: () => void;
};

// The `Events` routes of the server are its server-sent events: an item in the `data` of each event with no name, and
// `event: problem` for a failure after the 200, which ends the stream. The page is served on the server's own origin,
// so its session cookie goes with each request.

/** The wait before a stream closed for good is connected again, the first time, in milliseconds. */
const firstWait = 1_000;

/** The longest wait, after many failures in a row. */
const longestWait = 30_000;

/**
 * Follows a stream that does not end, until the function it returns is called, and connects it again however it was
 * lost: `EventSource` itself after a clean end or a network failure, and this after an answer that closes the source
 * for good, a 502 while the server restarts, a 401, or a problem, after a wait from a second, doubled by each
 * failure in a row up to 30 seconds.
 *
 * `request` is the call, as a `POST` whose answer is the stream: each connection is then a `readEvents`, and this
 * connects it again after the same wait, whatever ended it but a 4xx: a 401, which `onUnauthorized` is told instead, or
 * another, which `onRefused` is, as the same request would get it again; a 408 or a 429, which say to try again later,
 * wait as a lost stream does. Its wait starts again from a second once an event stream answers, not at any 200: a
 * proxy's page of its own is a failure.
 */
export function keepEvents<T>(
  url: string,
  { onItem, onOpen = () => {}, onDown = () => {}, onUnauthorized = () => {}, onRefused = () => {} }: KeptHandlers<T>,
  request?: RequestInit,
): () => void {
  let wait = firstWait;
  let stop = () => {};
  let timer: ReturnType<typeof setTimeout> | undefined;

  const opened = () => {
    wait = firstWait;
    onOpen();
  };

  const again = () => {
    timer = setTimeout(connect, wait);
    wait = Math.min(wait * 2, longestWait);
  };

  const ended = (error?: unknown) => {
    if (isUnauthorized(error)) {
      onUnauthorized();

      return;
    }

    if (isRefused(error)) {
      onRefused();

      return;
    }

    onDown();
    again();
  };

  const connect = () => {
    stop =
      request === undefined
        ? followEvents<T>(url, { onItem, onOpen: opened, onDown, onEnd: again })
        : readEvents<T>(url, { onItem, onOpen: opened, onEnd: ended }, request);
  };

  connect();

  return () => {
    clearTimeout(timer);
    stop();
  };
}

/** The answers below 500 that say to try again later, a timeout or too many requests, as a proxy may send. */
const transientStatuses: readonly number[] = [408, 429];

/**
 * Whether `error` is the server's answer below 500 that the same request gets again, as a body it does not take: not a
 * 408 nor a 429, which are tried again after the same wait as a lost stream.
 */
function isRefused(error: unknown): boolean {
  return (
    error instanceof ApiError && error.status >= 400 && error.status < 500 && !transientStatuses.includes(error.status)
  );
}

/**
 * Follows a stream that does not end, with `EventSource`, until the function it returns is called; `onDown` is told
 * each time it is lost. After a clean end the source connects again on its own, and `onOpen` is told; any other
 * answer than a 200 closes it for good, as a 5xx of a proxy while the server restarts, which `onEnd` is told with no
 * error, as the source sees no status.
 */
export function followEvents<T>(
  url: string,
  {
    onItem,
    onOpen = () => {},
    onEnd = () => {},
    onDown = () => {},
  }: EventHandlers<T> & Pick<KeptHandlers<T>, "onDown">,
): () => void {
  const source = new EventSource(url);

  source.onopen = () => onOpen();
  source.onmessage = (event: MessageEvent<string>) => onItem(JSON.parse(event.data) as T);
  source.addEventListener("problem", (event: MessageEvent<string>) => {
    const problem = JSON.parse(event.data) as Problem;

    source.close();
    onDown();
    onEnd(new ApiError(problem.status ?? 500, problem));
  });

  // Whether the source tries again on its own or is closed for good, the stream is lost until it opens again.
  source.onerror = () => {
    onDown();

    if (source.readyState === EventSource.CLOSED) {
      onEnd();
    }
  };

  return () => source.close();
}

/**
 * Reads a stream once, with `fetch`, until it ends or the function it returns is called: an answer that is not a
 * 200 is its `ApiError`, and a 200 that is no event stream an `Error`, which `onEnd` is told, and nothing connects
 * again. `request` is the call, a `GET` unless it
 * says otherwise, as a `POST` whose answer is the stream.
 */
export function readEvents<T>(
  url: string,
  { onItem, onOpen = () => {}, onEnd = () => {} }: EventHandlers<T>,
  request: RequestInit = {},
): () => void {
  const controller = new AbortController();

  function ended(error?: unknown) {
    if (!controller.signal.aborted) {
      onEnd(error);
    }
  }

  readAll(url, { ...request, signal: controller.signal }, onItem, onOpen).then(() => ended(), ended);

  return () => controller.abort();
}

async function readAll<T>(url: string, request: RequestInit, onItem: (item: T) => void, onOpen: () => void) {
  const response = await fetch(url, request);

  if (!response.ok) {
    throw await ApiError.read(response);
  }

  // A 204 or a 205 has no body: a stream that ends at once.
  if (response.body === null) {
    return;
  }

  // A 200 of something else, as a proxy's page of its own, is no stream that opened.
  if (!response.headers.get("Content-Type")?.startsWith("text/event-stream")) {
    throw new Error(`the server answered ${url} with no event stream`);
  }

  const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
  let buffer = "";

  // A stream closed as it answered, or as a chunk came, tells nothing: its caller may already follow another.
  const isClosed = () => request.signal?.aborted === true;

  if (isClosed()) {
    await reader.cancel();

    return;
  }

  onOpen();

  for (;;) {
    const { done, value } = await reader.read();

    if (done) {
      return;
    }

    if (isClosed()) {
      await reader.cancel();

      return;
    }

    // A chunk may end within an event: its start waits in `buffer` for the next one.
    const blocks = (buffer + value).split("\n\n");

    buffer = blocks.pop() ?? "";

    for (const block of blocks) {
      const { event, data } = parseEvent(block);

      if (data === undefined) {
        continue;
      }

      if (event === "problem") {
        const problem = JSON.parse(data) as Problem;

        throw new ApiError(problem.status ?? 500, problem);
      }

      onItem(JSON.parse(data) as T);
    }
  }
}

/** One event, its lines `field: value`; a line that starts with `:` is a comment. */
function parseEvent(block: string): { event: string | undefined; data: string | undefined } {
  let event: string | undefined;
  let data: string | undefined;

  for (const line of block.split("\n")) {
    const colon = line.indexOf(":");
    const field = colon < 0 ? line : line.slice(0, colon);
    const value = colon < 0 ? "" : line.slice(colon + 1).replace(/^ /, "");

    if (field === "event") {
      event = value;
    } else if (field === "data") {
      data = data === undefined ? value : `${data}\n${value}`;
    }
  }

  return { event, data };
}
