import type { SelfUpdateView, ServerHealth } from "#libs/api";

/** How often the wait reads Hangar again, the maintainer's decision. */
export const hangarPollMs = 2000;

/** How long the wait lasts from the start of the update, whatever it sees: a pull and an `up` take under 30 seconds. */
export const hangarWaitMs = 60_000;

/** What the wait sees between two reads: the update running on the same server, or no server answering. */
export type HangarPhase = "running" | "away";

/**
 * How Hangar's update ended, as the wait saw it: another server answers, at `version`; the same one says the update
 * ended, with nothing to restart or with a failure; or the minute passed with no server answering, or with the update
 * still running.
 */
export type HangarUpdateEnd =
  | { kind: "restarted"; version: string }
  | { kind: "up_to_date" }
  | { kind: "failed" }
  | { kind: "timed_out" }
  | { kind: "still_running" };

/** What the wait reads Hangar with, and whom it tells as it sees Hangar go away or come back. */
export type HangarWatch = {
  /**
   * The server's health, read anew, the read aborted with `signal`; it rejects when no server of Hangar's answers, as
   * a proxy's 502 or its HTML page.
   */
  readHealth: (signal: AbortSignal) => Promise<ServerHealth>;
  /** The state of the update, as the server that answers says it. */
  readStatus: () => Promise<SelfUpdateView>;
  /** Called each time the phase changes, from `running`, which the wait starts in. */
  onPhase: (phase: HangarPhase) => void;
};

/**
 * Waits for Hangar's update of itself, started on the server that answered `startedAt` on `/health`, until it ends:
 * every 2 seconds, the health first, where another `startedAt` is the server an update recreated, then, while the same
 * server answers, the update's state, where an update that ended tells how. A server that does not answer is away, as
 * it restarts. After a minute from the start, whatever it sees, the wait ends with the phase it saw last.
 */
export async function waitForHangar(startedAt: string, watch: HangarWatch): Promise<HangarUpdateEnd> {
  const deadline = Date.now() + hangarWaitMs;
  let phase: HangarPhase = "running";

  for (;;) {
    await delay(hangarPollMs);

    const seen = await look(startedAt, watch);

    if ("end" in seen) {
      return seen.end;
    }

    if (seen.phase !== phase) {
      phase = seen.phase;
      watch.onPhase(phase);
    }

    if (Date.now() >= deadline) {
      return phase === "away" ? { kind: "timed_out" } : { kind: "still_running" };
    }
  }
}

/** What one round of the wait sees: an end, or the phase the update is in. */
type Seen = { end: HangarUpdateEnd } | { phase: HangarPhase };

/** What one round of the wait sees, the health first, then the update's state while the same server answers. */
async function look(startedAt: string, watch: HangarWatch): Promise<Seen> {
  const health = await healthWithin(watch, hangarPollMs);

  if (health === undefined) {
    return { phase: "away" };
  }

  if (health.startedAt !== startedAt) {
    return { end: { kind: "restarted", version: health.version } };
  }

  return outcome(await statusOrNone(watch));
}

/** The health, or none when no server answered it within `ms`, or with what a server of Hangar's answers. */
async function healthWithin(watch: HangarWatch, ms: number): Promise<ServerHealth | undefined> {
  const abort = new AbortController();
  const timer = setTimeout(() => abort.abort(), ms);

  try {
    return await watch.readHealth(abort.signal);
  } catch {
    // What a restart looks like: a refused connection, a proxy's 502 or 404, its HTML page. The wait reads again.
    return undefined;
  } finally {
    clearTimeout(timer);
  }
}

/** The update's state, or none when the read failed: the next round reads it again. */
async function statusOrNone(watch: HangarWatch): Promise<SelfUpdateView | undefined> {
  try {
    return await watch.readStatus();
  } catch (failure) {
    // The query client already handled a 401, by the sign-in page; anything else is read again in 2 seconds.
    console.error("reading the state of Hangar's update", failure);

    return undefined;
  }
}

/**
 * The end that `status`, read on the server that started the update, says: one that succeeded there restarted
 * nothing, as a recreate would have replaced that server. Else the update runs, as `in_progress` or a failed read say.
 */
function outcome(status: SelfUpdateView | undefined): Seen {
  if (status?.state !== "ready") {
    return { phase: "running" };
  }

  switch (status.last) {
    case "succeeded":
      return { end: { kind: "up_to_date" } };
    case "failed":
      return { end: { kind: "failed" } };
    case null:
      return { phase: "running" };
  }
}

/** A promise kept after `ms`. */
function delay(ms: number): Promise<void> {
  return new Promise(resolve => setTimeout(resolve, ms));
}
