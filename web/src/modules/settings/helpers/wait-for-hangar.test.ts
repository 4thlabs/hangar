import { HttpResponse } from "msw";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createQueryClient, type SelfUpdateView, type ServerHealth } from "#libs/api";
import { getHealthCheckMockHandler, getSelfUpdateStatusMockHandler } from "#libs/api/mock";
import { network } from "#mock/network.ts";
import { readServerHealth } from "#modules/settings/api/server-health.ts";
import { readSelfUpdate, settingsQueries } from "#modules/settings/api/settings-queries.ts";
import {
  hangarPollMs,
  waitForHangar,
  type HangarPhase,
  type HangarUpdateEnd,
} from "#modules/settings/helpers/wait-for-hangar.ts";

/** The real `setTimeout`, taken before a test fakes it: the time a read of msw's takes is real. */
const realSetTimeout = globalThis.setTimeout.bind(globalThis);

/** How long the driver waits, in real time, for the reads of a step to answer before it takes them for hung. */
const answerMs = 250;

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

/** What `/self-update` answers at a round: the update's state, a 500, a 401, or an answer that never comes. */
type Status = SelfUpdateView | "server_error" | "unauthorized" | "hangs";

/** What the server answers at a round of the wait: its health, and the update's state when Hangar answers it. */
type Round = { health: Health; status?: Status };

/** An answer that never comes. */
function never(): Promise<never> {
  return new Promise(() => {});
}

/** The answer of `/health` that `health` says. */
function healthAnswer(health: Health): ServerHealth | Promise<ServerHealth> {
  switch (health) {
    case "late":
      return new Promise(resolve => setTimeout(() => resolve(before), 1000));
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
      return never();
    default:
      return health;
  }
}

/** The answer of `/self-update` that `status` says. */
function statusAnswer(status: Status): SelfUpdateView | Promise<never> {
  switch (status) {
    case "server_error":
      throw new HttpResponse(null, { status: 500 });
    case "unauthorized":
      throw new HttpResponse(null, { status: 401 });
    case "hangs":
      return never();
    default:
      return status;
  }
}

/** What a test may do before the wait starts, with the page's query client, and what a 401 of it calls. */
type WaitOptions = {
  beforeWait?: (client: ReturnType<typeof createQueryClient>) => void;
  onSignedOut?: () => void;
};

/**
 * Waits for an update started at the time the fake clock gives, the server answering each round as `rounds` says,
 * round 1 being the first read, 2 seconds after the start, and what comes before it; the last round goes on. The clock
 * goes on by a second at a time, once the reads made meanwhile answered, or took long enough, in real time, to be
 * taken for hung: those are left to the wait's own limits.
 *
 * @returns How the wait ended, after how many seconds, and the phases it went through.
 */
async function waitThrough(rounds: readonly Round[], { beforeWait, onSignedOut }: WaitOptions = {}) {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });

  const start = Date.now();

  const round = () => {
    const index = Math.round((Date.now() - start) / hangarPollMs) - 1;

    return rounds[Math.max(0, Math.min(index, rounds.length - 1))]!;
  };

  const pending = new Set<Promise<unknown>>();

  const track = <T>(read: Promise<T>) => {
    const settled: Promise<boolean> = read.then(
      () => pending.delete(settled),
      () => pending.delete(settled),
    );

    pending.add(settled);

    return read;
  };

  const phases: HangarPhase[] = [];
  const client = createQueryClient(onSignedOut);

  network.use(
    getHealthCheckMockHandler(() => healthAnswer(round().health)),
    getSelfUpdateStatusMockHandler(() => statusAnswer(round().status ?? inProgress)),
  );

  beforeWait?.(client);

  let end: HangarUpdateEnd | undefined;
  let endedAt = start;

  void waitForHangar(before.startedAt, {
    readHealth: signal => track(readServerHealth(signal)),
    readStatus: signal => track(readSelfUpdate(client, signal)),
    onPhase: phase => phases.push(phase),
  }).then(ended => {
    end = ended;
    endedAt = Date.now();
  });

  while (end === undefined) {
    // The reads of the step, the status's started once the health answered, until none is left or all seem hung.
    while (pending.size > 0) {
      const reads = [...pending];

      const answered = await Promise.race([
        Promise.all(reads).then(() => true),
        new Promise<boolean>(resolve => realSetTimeout(() => resolve(false), answerMs)),
      ]);

      await vi.advanceTimersByTimeAsync(0);

      if (!answered && reads.every(read => pending.has(read)) && pending.size === reads.length) {
        break;
      }
    }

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

    const waited = await waitThrough([
      { health: before },
      { health: before, status: "server_error" },
      { health: before, status: succeeded },
    ]);

    expect(waited).toEqual({ end: { kind: "up_to_date" }, seconds: 6, phases: [] });
    expect(logged).toHaveBeenCalledWith("reading the state of Hangar's update", expect.anything());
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
