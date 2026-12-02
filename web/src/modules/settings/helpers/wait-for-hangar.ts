import { ApiError, type SelfUpdateOutcome, type SelfUpdateView, type ServerHealth } from "#libs/api";

/** How often the wait reads Hangar again, the maintainer's decision. */
export const hangarPollMs = 2000;

/**
 * How long a read of Hangar may take, its health and the update's state together: past it, no server answered, as one
 * that stops gracefully or a proxy that holds the connection.
 */
export const hangarReadMs = 2000;

/** How long the wait lasts from the start of the update, whatever it sees: a pull and an `up` take under 30 seconds. */
export const hangarWaitMs = 60_000;

/**
 * How long the page the reload loaded waits for the relay of the update to end, to say how it ended: compose ends it
 * once it started the new Hangar.
 */
export const hangarSettleMs = 10_000;

/** What the wait sees between two reads: the update running on the same server, or no server answering. */
export type HangarPhase = "running" | "away";

/**
 * How Hangar's update ended, as the wait saw it: another server answers, at `version`; the same one says the update
 * ended, with nothing to restart or with a failure; the session is gone, and the sign-in page takes over; or the
 * minute passed with no server answering, or with the update still running.
 */
export type HangarUpdateEnd =
  | { kind: "restarted"; version: string }
  | { kind: "up_to_date" }
  | { kind: "failed" }
  | { kind: "signed_out" }
  | { kind: "timed_out" }
  | { kind: "still_running" };

/** What the wait reads Hangar with, and whom it tells as it sees Hangar go away or come back. */
export type HangarWatch = {
  /**
   * The server's health, read anew, the read aborted with `signal`; it rejects when no server of Hangar's answers, as
   * a proxy's 502 or its HTML page.
   */
  readHealth: (signal: AbortSignal) => Promise<ServerHealth>;
  /** The state of the update, as the server that answers says it, the read aborted with `signal`. */
  readStatus: (signal: AbortSignal) => Promise<SelfUpdateView>;
  /** Called each time the phase changes, from `running`, which the wait starts in. */
  onPhase: (phase: HangarPhase) => void;
};

/**
 * Waits for Hangar's update of itself, started on the server that answered `startedAt` on `/health`, until it ends:
 * every 2 seconds, the health first, where another `startedAt` is the server an update recreated, then, while the same
 * server answers, the update's state, where an update that ended tells how. A server that does not answer is away, as
 * it restarts. A minute after the start, whatever it sees, and even while a read waits, the wait ends with the phase it
 * saw last.
 */
export async function waitForHangar(startedAt: string, watch: HangarWatch): Promise<HangarUpdateEnd> {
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

    const seen = await abortingAfter(Math.min(hangarReadMs, left), signal => look(startedAt, watch, signal));

    if ("end" in seen) {
      return seen.end;
    }

    if (seen.phase !== undefined && seen.phase !== phase) {
      phase = seen.phase;
      watch.onPhase(phase);
    }
  }
}

/** What one round of the wait sees: an end, or the phase the update is in, `undefined` for the one seen last. */
type Seen = { end: HangarUpdateEnd } | { phase: HangarPhase | undefined };

/**
 * What one round of the wait sees, each read with `signal`, which ends the round's time: the health first; while the
 * same server answers, the update's state; and when that state ends the update, the health again, as a proxy may have
 * sent the state's read to the server the update recreated. Only a state read between two healths of the same server
 * is that server's.
 */
async function look(startedAt: string, watch: HangarWatch, signal: AbortSignal): Promise<Seen> {
  const health = await serverSeen(startedAt, watch, signal);

  if (health !== undefined) {
    return health;
  }

  let status: SelfUpdateView;

  try {
    status = await untilAborted(watch.readStatus(signal), signal);
  } catch (failure) {
    if (failure instanceof ApiError && failure.status === 401) {
      // The query client sent the page to the sign-in: there is nothing left to wait for.
      return { end: { kind: "signed_out" } };
    }

    // Another failure, or the round's time out, which tells nothing of the phase: the next round reads it again.
    console.error("reading the state of Hangar's update", failure);

    return { phase: undefined };
  }

  const end = outcome(status);

  if (end === undefined) {
    return { phase: "running" };
  }

  return (await serverSeen(startedAt, watch, signal)) ?? { end };
}

/**
 * What the health says of the server that answers it, when it is not the one that answered `startedAt`: none
 * answered, or another one did; `undefined` when the same one answered.
 */
async function serverSeen(startedAt: string, watch: HangarWatch, signal: AbortSignal): Promise<Seen | undefined> {
  const health = await healthOrNone(watch, signal);

  if (health === undefined) {
    return { phase: "away" };
  }

  if (health.startedAt !== startedAt) {
    return { end: { kind: "restarted", version: health.version } };
  }

  return undefined;
}

/** The health, or none when no server of Hangar's answered it before `signal`. */
async function healthOrNone(watch: HangarWatch, signal: AbortSignal): Promise<ServerHealth | undefined> {
  try {
    return await untilAborted(watch.readHealth(signal), signal);
  } catch {
    // What a restart looks like: a refused connection, a proxy's 502 or 404, its HTML page, or no answer in time. The
    // wait reads again.
    return undefined;
  }
}

/**
 * The end that `status`, read on the server that started the update, says: one that succeeded there restarted
 * nothing, as a recreate would have replaced that server. `undefined` while the update runs.
 */
function outcome(status: SelfUpdateView): HangarUpdateEnd | undefined {
  switch (lastOf(status)) {
    case "succeeded":
      return { kind: "up_to_date" };
    case "failed":
      return { kind: "failed" };
    case undefined:
      return undefined;
  }
}

/**
 * How the last update ended, as `status` says it; `undefined` while the relay runs, before any ended, or for a state
 * or an outcome a later server sends that this page does not know.
 */
function lastOf(status: SelfUpdateView): SelfUpdateOutcome | undefined {
  if (status.state !== "ready") {
    return undefined;
  }

  // Not a switch on the contract's values: a later server may send one this page does not have.
  if (status.last === "succeeded" || status.last === "failed") {
    return status.last;
  }

  return undefined;
}

/**
 * How the update that recreated Hangar ended, for the page the reload loaded: the state the new server reads, read
 * again every 2 seconds while its relay runs, for at most 10 seconds; `undefined` when it cannot tell, as for a
 * session gone, a read that keeps failing, or no relay that ended.
 */
export async function lastHangarUpdate(
  readStatus: (signal: AbortSignal) => Promise<SelfUpdateView>,
): Promise<SelfUpdateOutcome | undefined> {
  const deadline = Date.now() + hangarSettleMs;

  for (;;) {
    let status: SelfUpdateView | undefined;

    try {
      status = await readWithin(Math.min(hangarReadMs, deadline - Date.now()), readStatus);
    } catch (failure) {
      if (failure instanceof ApiError && failure.status === 401) {
        return undefined;
      }

      console.error("reading how Hangar's update ended", failure);
    }

    if (status?.state === "ready") {
      return lastOf(status);
    }

    const pause = Math.min(hangarPollMs, deadline - Date.now());

    if (pause <= 0) {
      return undefined;
    }

    await delay(pause);
  }
}

/**
 * What `read` gives within `ms`: past it, the signal `read` reads with aborts, and the promise rejects with its reason,
 * even if `read` goes on.
 */
export function readWithin<T>(ms: number, read: (signal: AbortSignal) => Promise<T>): Promise<T> {
  return abortingAfter(ms, signal => untilAborted(read(signal), signal));
}

/**
 * What `run` gives, the signal it gets aborting after `ms`. `run` reads with it, and each read ends once it aborts: a
 * round of the wait, whose reads each say what their abort means.
 */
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
