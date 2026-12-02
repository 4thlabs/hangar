import { HttpResponse } from "msw";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createQueryClient, type SelfUpdateView, type ServerHealth } from "#libs/api";
import { getHealthCheckMockHandler, getSelfUpdateStatusMockHandler } from "#libs/api/mock";
import { network } from "#mock/network.ts";
import { readServerHealth } from "#modules/settings/api/server-health.ts";
import { readSelfUpdate } from "#modules/settings/api/settings-queries.ts";
import {
  hangarPollMs,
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
 * What `/health` answers at a round: a server's health, a proxy's answer while Hangar is away, or no answer at all, a
 * connection refused.
 */
type Health = ServerHealth | "bad_gateway" | "html_not_found" | "html_page" | "no_start" | "refused";

/** What the server answers at a round of the wait: its health, and the update's state when Hangar answers it. */
type Round = { health: Health; status?: SelfUpdateView | "server_error" };

/** The answer of `/health` that `health` says. */
function healthAnswer(health: Health): ServerHealth {
  switch (health) {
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
    default:
      return health;
  }
}

/**
 * Waits for an update started at the time the fake clock gives, the server answering each round as `rounds` says,
 * round 1 being the first read, 2 seconds after the start; the last round goes on. Each round, the clock goes on by
 * 2 seconds, then the reads the wait made are awaited.
 *
 * @returns How the wait ended, after how many seconds, and the phases it went through.
 */
async function waitThrough(rounds: readonly Round[]) {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });

  const start = Date.now();
  const round = () => rounds[Math.min(Math.round((Date.now() - start) / hangarPollMs), rounds.length) - 1]!;
  const reads: Promise<unknown>[] = [];

  const track = <T>(read: Promise<T>) => {
    reads.push(read.catch(() => undefined));

    return read;
  };

  const phases: HangarPhase[] = [];
  const client = createQueryClient();

  network.use(
    getHealthCheckMockHandler(() => healthAnswer(round().health)),
    getSelfUpdateStatusMockHandler(() => {
      const status = round().status ?? inProgress;

      if (status === "server_error") {
        throw new HttpResponse(null, { status: 500 });
      }

      return status;
    }),
  );

  let end: HangarUpdateEnd | undefined;

  void waitForHangar(before.startedAt, {
    readHealth: signal => track(readServerHealth(signal)),
    readStatus: () => track(readSelfUpdate(client)),
    onPhase: phase => phases.push(phase),
  }).then(ended => (end = ended));

  while (end === undefined) {
    await vi.advanceTimersByTimeAsync(hangarPollMs);

    // The reads of the round, the status's started once the health answered.
    while (reads.length > 0) {
      await Promise.all(reads.splice(0));
      await vi.advanceTimersByTimeAsync(0);
    }
  }

  return { end, seconds: (Date.now() - start) / 1000, phases };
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
});
