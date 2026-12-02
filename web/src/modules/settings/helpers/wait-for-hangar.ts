import { ApiError, SelfUpdateOutcome, SelfUpdateUnavailable, type SelfUpdateView } from "#libs/api";

/** How often the wait reads Hangar again, the maintainer's decision. */
export const hangarPollMs = 2000;

/**
 * How long a read of the update's state may take: past it, no server answered, as one that stops gracefully or a proxy
 * that holds the connection.
 */
export const hangarReadMs = 2000;

/** How long the wait lasts from the start of the update, whatever it sees: a pull and an `up` take under 30 seconds. */
export const hangarWaitMs = 60_000;

/**
 * How long the page the reload loaded waits for the relay of the update to end, to say how it ended: compose ends it
 * once it started the new Hangar.
 */
export const hangarSettleMs = 10_000;

/** What the wait sees between two reads: the update running, or no server answering. */
export type HangarPhase = "running" | "away";

/**
 * How Hangar's update ended, as the wait saw it: another server answers, the one the update created or one of another
 * version; the server it started on says the update ended, with nothing to restart or with a failure; the session is
 * gone, and the sign-in page takes over; or the minute passed with no server answering, or with the update still
 * running.
 */
export type HangarUpdateEnd =
  | { kind: "restarted" }
  | { kind: "up_to_date" }
  | { kind: "failed" }
  | { kind: "signed_out" }
  | { kind: "timed_out" }
  | { kind: "still_running" };

/** What the wait reads Hangar with, and whom it tells as it sees Hangar go away or come back. */
export type HangarWatch = {
  /**
   * The answer of `GET /self-update`, its JSON read, the read aborted with `signal`. It is checked here, not trusted:
   * a proxy or a server of another version may answer it.
   */
  readStatus: (signal: AbortSignal) => Promise<unknown>;
  /** Called each time the phase changes, from `running`, which the wait starts in. */
  onPhase: (phase: HangarPhase) => void;
};

/**
 * Waits for Hangar's update of itself until it ends, reading `/self-update` every 2 seconds, once, where the server
 * that answers says whether the update created it and how the update ended: each round decides on one answer, so on
 * one server. A read that fails or is cut is no answer, Hangar away as it restarts. A minute after the start, whatever
 * it sees, and even while a read waits, the wait ends with the phase it saw last.
 */
export async function waitForHangar(watch: HangarWatch): Promise<HangarUpdateEnd> {
  const deadline = Date.now() + hangarWaitMs;
  let phase: HangarPhase = "running";

  for (;;) {
    const pause = Math.min(hangarPollMs, deadline - Date.now());

    // A round that reached the deadline ends the wait at once.
    if (pause > 0) {
      await delay(pause);
    }

    const left = deadline - Date.now();

    if (left <= 0) {
      return phase === "away" ? { kind: "timed_out" } : { kind: "still_running" };
    }

    const answer = await answerWithin(Math.min(hangarReadMs, left), watch.readStatus, "waiting for Hangar's update");
    const seen = seenIn(answer);

    if ("end" in seen) {
      return seen.end;
    }

    if (seen.phase !== phase) {
      phase = seen.phase;
      watch.onPhase(phase);
    }
  }
}

/** What one round of the wait sees: an end, or the phase the update is in. */
type Seen = { end: HangarUpdateEnd } | { phase: HangarPhase };

/** What the wait sees in one answer of `/self-update`. */
function seenIn(answer: Answer): Seen {
  if (answer.kind === "signed_out") {
    return { end: { kind: "signed_out" } };
  }

  if (answer.kind === "none") {
    return { phase: "away" };
  }

  const { run } = answer;

  switch (run) {
    case "absent":
      // The page's own server always sends `run`: one that does not is of another version, as a rollback's.
      return { end: { kind: "restarted" } };
    case null:
      // No relay is left: none can be after a 202, but for one removed by hand, which the minute ends.
      return { phase: "running" };
  }

  if (run.createdThisServer) {
    return { end: { kind: "restarted" } };
  }

  switch (run.outcome) {
    case "succeeded":
      return { end: { kind: "up_to_date" } };
    case "failed":
      return { end: { kind: "failed" } };
    case null:
      return { phase: "running" };
  }
}

/**
 * How the update that recreated Hangar ended, for the page the reload loaded: `updated` when the server that answers
 * says the update created it and succeeded, `failed` when it failed, read again every 2 seconds while its relay runs,
 * for at most 10 seconds; `undefined` when it cannot tell, as for another server, a session gone, or a read that keeps
 * failing.
 */
export async function hangarUpdateAfterReload(
  readStatus: (signal: AbortSignal) => Promise<unknown>,
): Promise<"updated" | "failed" | undefined> {
  const deadline = Date.now() + hangarSettleMs;

  for (;;) {
    const left = deadline - Date.now();
    const answer = await answerWithin(Math.min(hangarReadMs, left), readStatus, "reading how Hangar's update ended");

    if (answer.kind === "signed_out") {
      return undefined;
    }

    if (answer.kind === "view") {
      const { run } = answer;

      if (run === "absent" || run === null) {
        return undefined;
      }

      switch (run.outcome) {
        case "succeeded":
          return run.createdThisServer ? "updated" : undefined;
        case "failed":
          return "failed";
        case null:
          break;
      }
    }

    const pause = Math.min(hangarPollMs, deadline - Date.now());

    if (pause <= 0) {
      return undefined;
    }

    await delay(pause);
  }
}

/** The update as a view of `/self-update` tells it, in the words this page knows. */
type Run = {
  /** How it ended, `null` while it runs, and for an outcome of a later server, which this page does not know. */
  outcome: SelfUpdateOutcome | null;
  createdThisServer: boolean;
};

/**
 * One answer of `/self-update`: none, from no server of Hangar's, or none in time; the session gone; or a view, with
 * its run, `null` when no relay is left, `absent` when the server sends none.
 */
type Answer = { kind: "none" } | { kind: "signed_out" } | { kind: "view"; run: Run | null | "absent" };

/**
 * The answer `read` gives within `ms`, as data: the one place that reads it, its `try` around the read alone. A read
 * that fails or is cut is no answer, but for a 401, the session gone, which the query client sends to the sign-in.
 */
async function answerWithin(
  ms: number,
  read: (signal: AbortSignal) => Promise<unknown>,
  doing: string,
): Promise<Answer> {
  let json: unknown;

  try {
    json = await abortingAfter(ms, signal => untilAborted(read(signal), signal));
  } catch (failure) {
    if (failure instanceof ApiError && failure.status === 401) {
      return { kind: "signed_out" };
    }

    // What a restart looks like, as a refused connection, a proxy's 502 or its HTML page, or no answer in time.
    console.error(doing, failure);

    return { kind: "none" };
  }

  const view = viewIn(json);

  if (view === undefined) {
    console.error(doing, "an answer that is no view of the update", json);

    return { kind: "none" };
  }

  return view;
}

/**
 * Whether `json`, an answer of `/self-update`, is a view of the update in the words of this page's contract, which the
 * card may show: a reason or an outcome of a server of another version is none, as the card has no words for it.
 */
export function isSelfUpdateView(json: unknown): json is SelfUpdateView {
  if (!isRecord(json) || !isContractRun(json.run)) {
    return false;
  }

  switch (json.state) {
    case "ready":
      return typeof json.image === "string";
    case "unavailable":
      return Object.values(SelfUpdateUnavailable).some(reason => reason === json.reason);
    default:
      return false;
  }
}

/** Whether `run` is the run of a view in the words of this page's contract, `null` included. */
function isContractRun(run: unknown): boolean {
  if (run === null) {
    return true;
  }

  return (
    isRecord(run) &&
    typeof run.createdThisServer === "boolean" &&
    (run.outcome === null || Object.values(SelfUpdateOutcome).some(outcome => outcome === run.outcome))
  );
}

/** The view `json` is, checked rather than cast; `undefined` for JSON that is none, as a proxy's. */
function viewIn(json: unknown): Answer | undefined {
  if (!isRecord(json) || typeof json.state !== "string") {
    return undefined;
  }

  if (!("run" in json)) {
    return { kind: "view", run: "absent" };
  }

  const { run } = json;

  if (run === null) {
    return { kind: "view", run: null };
  }

  if (!isRecord(run) || typeof run.createdThisServer !== "boolean") {
    return undefined;
  }

  const { outcome } = run;

  if (outcome !== null && typeof outcome !== "string") {
    return undefined;
  }

  // Not a switch on the contract's values: a later server may send one this page does not have.
  const known = outcome === "succeeded" || outcome === "failed" ? outcome : null;

  return { kind: "view", run: { outcome: known, createdThisServer: run.createdThisServer } };
}

/** Whether `value` is an object, whose members may be read. */
function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** What `run` gives, the signal it gets aborting after `ms`. */
async function abortingAfter<T>(ms: number, run: (signal: AbortSignal) => Promise<T>): Promise<T> {
  const abort = new AbortController();
  const timer = setTimeout(() => abort.abort(new Error(`no answer within ${ms} ms`)), ms);

  try {
    return await run(abort.signal);
  } finally {
    clearTimeout(timer);
  }
}

/** What `read` gives, or the reason of `signal` once it aborts, even if `read` goes on. */
function untilAborted<T>(read: Promise<T>, signal: AbortSignal): Promise<T> {
  const aborted = new Promise<never>((_resolve, reject) => {
    signal.addEventListener("abort", () => reject(toError(signal.reason)), { once: true });
  });

  return Promise.race([read, aborted]);
}

/** `reason` as an `Error`. */
function toError(reason: unknown): Error {
  return reason instanceof Error ? reason : new Error(String(reason));
}

/** A promise kept after `ms`. */
function delay(ms: number): Promise<void> {
  return new Promise(resolve => setTimeout(resolve, ms));
}
