import { HttpResponse } from "msw";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createQueryClient, type SelfUpdateView, type ServerHealth } from "#libs/api";
import { getHealthCheckMockHandler, getSelfUpdateStatusMockHandler } from "#libs/api/mock";
import { network } from "#mock/network.ts";
import { readServerHealth } from "#modules/settings/api/server-health.ts";
import { readSelfUpdate, settingsQueries } from "#modules/settings/api/settings-queries.ts";
import {
  hangarPollMs,
  lastHangarUpdate,
  waitForHangar,
  type HangarPhase,
  type HangarUpdateEnd,
} from "#modules/settings/helpers/wait-for-hangar.ts";

/** The server that answered before the update. */
const before: ServerHealth = { version: "2.1.0-dev", startedAt: "2026-12-02T08:00:00.000Z" };

/** The server the update recreated, from a new image. */
const after: ServerHealth = { version: "2.1.1-dev", startedAt: "2026-12-02T08:00:09.000Z" };

const inProgress: SelfUpdateView = { state: "unavailable", reason: "in_progress" };
const succeeded: SelfUpdateView = { state: "ready", image: "ghcr.io/4thlabs/hangar:edge", last: "succeeded" };
const failed: SelfUpdateView = { state: "ready", image: "ghcr.io/4thlabs/hangar:edge", last: "failed" };

/**
 * What `/health` answers at a round: a server's health, the one before the update a second late, a proxy's answer
 * while Hangar is away, no answer at all, a connection refused, or an answer that never comes.
 */
type Health = ServerHealth | "late" | "bad_gateway" | "html_not_found" | "html_page" | "no_start" | "refused" | "hangs";

/**
 * What `/self-update` answers at a round: the update's state, one with an outcome a later server may send, a 500, a
 * 401, or an answer that never comes.
 */
type Status = SelfUpdateView | "unknown_last" | "server_error" | "unauthorized" | "hangs";

/**
 * What the server answers at a round of the wait: its health; the update's state when Hangar answers it; and the
 * health read after a state that ends the update, the first health unless said, as a proxy may send each read to
 * another server.
 */
type Round = { health: Health; status?: Status; confirm?: Health };

/** A promise, and what keeps it: the driver awaits the next change of the network on it. */
function deferred(): { promise: Promise<void>; resolve: () => void } {
  let resolve = () => {};
  const promise = new Promise<void>(keep => (resolve = keep));

  return { promise, resolve };
}

/**
 * The network of a test, as the driver of the clock sees it: the reads in flight, and those of them that wait on the
 * clock to answer, or never answer, so that the clock goes on once every other read has answered, with no wait in real
 * time.
 */
function trackedNetwork() {
  const pending = new Set<Promise<unknown>>();
  let stalled = 0;
  let changed = deferred();

  const notify = () => {
    changed.resolve();
    changed = deferred();
  };

  return {
    /** Keeps `read`, made with `signal`, as in flight until it settles: aborted, it was stalled. */
    track<T>(read: Promise<T>, signal: AbortSignal): Promise<T> {
      const settled = read.then(
        () => undefined,
        () => undefined,
      );

      pending.add(settled);
      void settled.then(() => {
        pending.delete(settled);

        if (signal.aborted) {
          stalled -= 1;
        }

        notify();
      });

      return read;
    },
    /** An answer that never comes, which only the read's abort ends. */
    never(): Promise<never> {
      stalled += 1;
      notify();

      return new Promise(() => {});
    },
    /** An answer that comes once the fake clock went on by `ms`. */
    after<T>(ms: number, answer: T): Promise<T> {
      stalled += 1;
      notify();

      return new Promise<T>(resolve => setTimeout(() => resolve(answer), ms)).finally(() => {
        stalled -= 1;
        notify();
      });
    },
    /** Until each read in flight has answered, but those that wait on the clock. */
    async answered(): Promise<void> {
      while (pending.size > stalled) {
        await changed.promise;
        // What the answer started: the status's read once the health answered, the end of the wait.
        await vi.advanceTimersByTimeAsync(0);
      }
    },
  };
}

/** What a test may do before the wait starts, with the page's query client, and what a 401 of it calls. */
type WaitOptions = {
  beforeWait?: (client: ReturnType<typeof createQueryClient>) => void;
  onSignedOut?: () => void;
};

/**
 * Waits for an update started at the time the fake clock gives, the server answering each round as `rounds` says,
 * round 1 being the first read, 2 seconds after the start, and what comes before it; the last round goes on. The clock
 * goes on by a second at a time, once every read made meanwhile answered, but those that wait on the clock.
 *
 * @returns How the wait ended, after how many seconds, and the phases it went through.
 */
async function waitThrough(rounds: readonly Round[], { beforeWait, onSignedOut }: WaitOptions = {}) {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });

  const start = Date.now();
  const reads = trackedNetwork();
  const healthReads = new Map<number, number>();

  const round = () => {
    const index = Math.max(0, Math.min(Math.round((Date.now() - start) / hangarPollMs) - 1, rounds.length - 1));

    return { index, ...rounds[index]! };
  };

  /** The answer of `/health` that `health` says. */
  const healthAnswer = (health: Health): ServerHealth | Promise<ServerHealth> => {
    switch (health) {
      case "late":
        return reads.after(1000, before);
      case "bad_gateway":
        throw new HttpResponse("Bad Gateway", { status: 502, headers: { "Content-Type": "text/plain" } });
      case "html_not_found":
        throw HttpResponse.html("<html><body>404 page not found</body></html>", { status: 404 });
      case "html_page":
        throw HttpResponse.html("<html><body>Starting…</body></html>", { status: 200 });
      case "no_start":
        throw HttpResponse.json({ version: "2.0.0" });
      case "refused":
        throw HttpResponse.error();
      case "hangs":
        return reads.never();
      default:
        return health;
    }
  };

  /** The answer of `/self-update` that `status` says. */
  const statusAnswer = (status: Status): SelfUpdateView | Promise<SelfUpdateView> => {
    switch (status) {
      case "unknown_last":
        throw HttpResponse.json({ state: "ready", image: "ghcr.io/4thlabs/hangar:edge", last: "pulled_only" });
      case "server_error":
        throw new HttpResponse(null, { status: 500 });
      case "unauthorized":
        throw new HttpResponse(null, { status: 401 });
      case "hangs":
        return reads.never();
      default:
        return status;
    }
  };

  const phases: HangarPhase[] = [];
  const client = createQueryClient(onSignedOut);

  network.use(
    getHealthCheckMockHandler(() => {
      const { index, health, confirm } = round();
      const nth = (healthReads.get(index) ?? 0) + 1;

      healthReads.set(index, nth);

      return healthAnswer(nth === 1 ? health : (confirm ?? health));
    }),
    getSelfUpdateStatusMockHandler(() => statusAnswer(round().status ?? inProgress)),
  );

  beforeWait?.(client);

  let end: HangarUpdateEnd | undefined;
  let endedAt = start;

  void waitForHangar(before.startedAt, {
    readHealth: signal => reads.track(readServerHealth(signal), signal),
    readStatus: signal => reads.track(readSelfUpdate(client, signal), signal),
    onPhase: phase => phases.push(phase),
  }).then(ended => {
    end = ended;
    endedAt = Date.now();
  });

  while (end === undefined) {
    await reads.answered();
    await vi.advanceTimersByTimeAsync(1000);
  }

  return { end, seconds: (endedAt - start) / 1000, phases };
}

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe("waitForHangar", () => {
  it("ends on the new server once the update recreated Hangar from a new image", async () => {
    const waited = await waitThrough([
      { health: before },
      { health: before },
      { health: "refused" },
      { health: "refused" },
      { health: after },
    ]);

    expect(waited).toEqual({ end: { kind: "restarted", version: "2.1.1-dev" }, seconds: 10, phases: ["away"] });
  });

  it("ends on the new server when the restart fell between two reads", async () => {
    const waited = await waitThrough([{ health: before }, { health: before }, { health: after }]);

    expect(waited).toEqual({ end: { kind: "restarted", version: "2.1.1-dev" }, seconds: 6, phases: [] });
  });

  it("ends on the new server when the image is the same but the container was recreated", async () => {
    const recreated: ServerHealth = { version: before.version, startedAt: after.startedAt };
    const waited = await waitThrough([{ health: before }, { health: "refused" }, { health: recreated }]);

    expect(waited.end).toEqual({ kind: "restarted", version: "2.1.0-dev" });
  });

  it("says Hangar is up to date when the update succeeded and the same server still answers", async () => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    const card = settingsQueries.selfUpdate().queryKey;
    const states: (string | undefined)[] = [];

    const waited = await waitThrough(
      [{ health: before }, { health: before, status: "server_error" }, { health: before, status: succeeded }],
      {
        beforeWait: client => {
          client.setQueryData(card, inProgress);
          client.getQueryCache().subscribe(() => states.push(client.getQueryState(card)?.status));
        },
      },
    );

    expect(waited).toEqual({ end: { kind: "up_to_date" }, seconds: 6, phases: [] });
    expect(logged).toHaveBeenCalledWith("reading the state of Hangar's update", expect.anything());
    // The card's read never failed with the wait's: it shows what the wait read.
    expect(states).not.toContain("error");
  });

  it("takes the state for the new server's when the health read after it is the new server's", async () => {
    const waited = await waitThrough([{ health: before }, { health: before, status: succeeded, confirm: after }]);

    expect(waited).toEqual({ end: { kind: "restarted", version: "2.1.1-dev" }, seconds: 4, phases: [] });
  });

  it("does not trust a state when no server answers the health read after it", async () => {
    const waited = await waitThrough([
      { health: before, status: succeeded, confirm: "bad_gateway" },
      { health: after },
    ]);

    expect(waited).toEqual({ end: { kind: "restarted", version: "2.1.1-dev" }, seconds: 4, phases: ["away"] });
  });

  it("takes an outcome a later server sends, which this page does not know, for an update that runs", async () => {
    const waited = await waitThrough([{ health: before, status: "unknown_last" }, { health: after }]);

    expect(waited).toEqual({ end: { kind: "restarted", version: "2.1.1-dev" }, seconds: 4, phases: [] });
  });

  it("keeps the phase it saw when the state cannot be read", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});

    const waited = await waitThrough([{ health: "bad_gateway" }, { health: before, status: "server_error" }]);

    expect(waited).toEqual({ end: { kind: "timed_out" }, seconds: 60, phases: ["away"] });
  });

  it("says the update failed when its relay exited with an error", async () => {
    const waited = await waitThrough([{ health: before }, { health: before, status: failed }]);

    expect(waited).toEqual({ end: { kind: "failed" }, seconds: 4, phases: [] });
  });

  it("says how the update ended when its relay ended before the first read", async () => {
    const waited = await waitThrough([{ health: before, status: succeeded }]);

    expect(waited).toEqual({ end: { kind: "up_to_date" }, seconds: 2, phases: [] });
  });

  it("ends a minute after the start when Hangar never comes back", async () => {
    const waited = await waitThrough([{ health: before }, { health: "bad_gateway" }]);

    expect(waited).toEqual({ end: { kind: "timed_out" }, seconds: 60, phases: ["away"] });
  });

  it("ends a minute after the start when the update still runs", async () => {
    const waited = await waitThrough([{ health: before }]);

    expect(waited).toEqual({ end: { kind: "still_running" }, seconds: 60, phases: [] });
  });

  it("takes a proxy's answers for Hangar away, and Hangar back once it answers", async () => {
    const waited = await waitThrough([
      { health: "bad_gateway" },
      { health: "html_not_found" },
      { health: "html_page" },
      { health: "no_start" },
      { health: before },
      { health: after },
    ]);

    expect(waited).toEqual({
      end: { kind: "restarted", version: "2.1.1-dev" },
      seconds: 12,
      phases: ["away", "running"],
    });
  });

  it("takes a health that never answers for Hangar away, and reads again", async () => {
    const waited = await waitThrough([{ health: "hangs" }, { health: after }]);

    expect(waited).toEqual({ end: { kind: "restarted", version: "2.1.1-dev" }, seconds: 6, phases: ["away"] });
  });

  it("reads the update's state again after a read of it that never answered", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});

    const waited = await waitThrough([
      { health: before, status: "hangs" },
      { health: before, status: succeeded },
    ]);

    expect(waited).toEqual({ end: { kind: "up_to_date" }, seconds: 6, phases: [] });
  });

  it("ends at the minute even while a read of the update's state waits for its answer", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});

    // The first health answers a second late: the reads go on at odd seconds, the last at 59, which hangs.
    const waited = await waitThrough([
      { health: "late" },
      ...Array.from({ length: 28 }, (): Round => ({ health: before })),
      { health: before, status: "hangs" },
    ]);

    expect(waited).toEqual({ end: { kind: "still_running" }, seconds: 60, phases: [] });
  });

  it("ends at the minute even while a read of the health waits for its answer", async () => {
    const waited = await waitThrough([
      ...Array.from({ length: 28 }, (): Round => ({ health: "bad_gateway" })),
      { health: "hangs" },
    ]);

    expect(waited).toEqual({ end: { kind: "timed_out" }, seconds: 60, phases: ["away"] });
  });

  it("stops waiting once the session is gone, the sign-in page taking over", async () => {
    const onSignedOut = vi.fn();
    const waited = await waitThrough([{ health: before, status: "unauthorized" }, { health: after }], { onSignedOut });

    expect(waited).toEqual({ end: { kind: "signed_out" }, seconds: 2, phases: [] });
    expect(onSignedOut).toHaveBeenCalledOnce();
  });

  it("reads the update's state anew rather than joining a read the start made, which retries a 500", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});

    // The start's read, at once, fails, and is retried after 1 then 2 seconds, the second time on its success.
    const waited = await waitThrough(
      [
        { health: before, status: "server_error" },
        { health: before, status: succeeded },
      ],
      { beforeWait: client => void client.prefetchQuery(settingsQueries.selfUpdate()) },
    );

    expect(waited).toEqual({ end: { kind: "up_to_date" }, seconds: 4, phases: [] });
  });
});

describe("lastHangarUpdate", () => {
  /** How the update ended, the new server answering each read with the next of `answers`, the last going on. */
  async function lastAfter(answers: readonly (SelfUpdateView | Error)[]) {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });

    const start = Date.now();
    let reads = 0;
    let last: unknown = "pending";
    let endedAt = start;

    void lastHangarUpdate(async () => {
      const answer = answers[Math.min(reads, answers.length - 1)]!;

      reads += 1;

      if (answer instanceof Error) {
        throw answer;
      }

      return answer;
    }).then(outcome => {
      last = outcome;
      endedAt = Date.now();
    });

    while (last === "pending") {
      await vi.advanceTimersByTimeAsync(1000);
    }

    return { last, reads, seconds: (endedAt - start) / 1000 };
  }

  it("says how the update ended as the new server reads its relay", async () => {
    expect(await lastAfter([succeeded])).toEqual({ last: "succeeded", reads: 1, seconds: 0 });
    expect(await lastAfter([failed])).toEqual({ last: "failed", reads: 1, seconds: 0 });
  });

  it("reads the state again while the relay still runs", async () => {
    expect(await lastAfter([inProgress, inProgress, succeeded])).toEqual({ last: "succeeded", reads: 3, seconds: 4 });
  });

  it("tells nothing when no relay ended within 10 seconds, or none ended at all", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});

    expect(await lastAfter([inProgress])).toMatchObject({ last: undefined, seconds: 10 });
    expect(await lastAfter([new Error("no answer")])).toMatchObject({ last: undefined, seconds: 10 });
    expect(await lastAfter([{ ...succeeded, last: null }])).toEqual({ last: undefined, reads: 1, seconds: 0 });
  });
});
