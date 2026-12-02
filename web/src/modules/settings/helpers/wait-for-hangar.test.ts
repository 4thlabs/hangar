import { HttpResponse } from "msw";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError, createQueryClient, type SelfUpdateOutcome, type SelfUpdateView } from "#libs/api";
import { getSelfUpdateStatusMockHandler } from "#libs/api/mock";
import { network } from "#mock/network.ts";
import { readSelfUpdate, settingsQueries } from "#modules/settings/api/settings-queries.ts";
import {
  hangarPollMs,
  hangarUpdateAfterReload,
  waitForHangar,
  type HangarPhase,
  type HangarUpdateEnd,
} from "#modules/settings/helpers/wait-for-hangar.ts";

const image = "ghcr.io/4thlabs/hangar:edge";

/** The relay runs, as the server it started on reads it. */
const oldRunning: SelfUpdateView = {
  state: "unavailable",
  reason: "in_progress",
  run: { outcome: null, createdThisServer: false },
};

/** The relay still runs, as the server it created reads it: compose exits once the new Hangar started. */
const newRunning: SelfUpdateView = {
  state: "unavailable",
  reason: "in_progress",
  run: { outcome: null, createdThisServer: true },
};

/** The relay ended as `outcome`, read from a server it created, or not. */
function ended(outcome: SelfUpdateOutcome, createdThisServer: boolean): SelfUpdateView {
  return { state: "ready", image, run: { outcome, createdThisServer } };
}

const oldSucceeded = ended("succeeded", false);
const oldFailed = ended("failed", false);
const newSucceeded = ended("succeeded", true);
const newFailed = ended("failed", true);

/**
 * What `/self-update` answers at a round: a view, at once or after `after` ms; one of a server older than the page,
 * with no `run`; one with an outcome of a later server; JSON that is no view; a proxy's answer while Hangar is away; a
 * connection refused; a 500; a 401; or an answer that never comes.
 */
type Answer =
  | SelfUpdateView
  | { after: number; view: SelfUpdateView }
  | "older"
  | "unknown_outcome"
  | "unknown_reason"
  | "no_view"
  | "bad_gateway"
  | "html_not_found"
  | "html_page"
  | "refused"
  | "server_error"
  | "unauthorized"
  | "hangs";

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
 * Waits for an update started at the time the fake clock gives, `/self-update` answering each round as `rounds` says,
 * round 1 being the first read, 2 seconds after the start, and what comes before it; the last round goes on. The clock
 * goes on by a second at a time, once every read made meanwhile answered, but those that wait on the clock.
 *
 * @returns How the wait ended, after how many seconds, and the phases it went through.
 */
async function waitThrough(rounds: readonly Answer[], { beforeWait, onSignedOut }: WaitOptions = {}) {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });

  const start = Date.now();
  const reads = trackedNetwork();

  const round = () => {
    const index = Math.max(0, Math.min(Math.round((Date.now() - start) / hangarPollMs) - 1, rounds.length - 1));

    return rounds[index]!;
  };

  /** The answer of `/self-update` that `answer` says. */
  const statusAnswer = (answer: Answer): SelfUpdateView | Promise<SelfUpdateView> => {
    switch (answer) {
      case "older":
        throw HttpResponse.json({ state: "ready", image });
      case "unknown_outcome":
        throw HttpResponse.json({ state: "ready", image, run: { outcome: "pulled_only", createdThisServer: false } });
      case "unknown_reason":
        throw HttpResponse.json({
          state: "unavailable",
          reason: "paused",
          run: { outcome: null, createdThisServer: false },
        });
      case "no_view":
        throw HttpResponse.json({ version: "2.0.0" });
      case "bad_gateway":
        throw new HttpResponse("Bad Gateway", { status: 502, headers: { "Content-Type": "text/plain" } });
      case "html_not_found":
        throw HttpResponse.html("<html><body>404 page not found</body></html>", { status: 404 });
      case "html_page":
        throw HttpResponse.html("<html><body>Starting…</body></html>", { status: 200 });
      case "refused":
        throw HttpResponse.error();
      case "server_error":
        throw new HttpResponse(null, { status: 500 });
      case "unauthorized":
        throw new HttpResponse(null, { status: 401 });
      case "hangs":
        return reads.never();
      default:
        return "after" in answer ? reads.after(answer.after, answer.view) : answer;
    }
  };

  const phases: HangarPhase[] = [];
  const client = createQueryClient(onSignedOut);

  vi.spyOn(console, "error").mockImplementation(() => {});
  network.use(getSelfUpdateStatusMockHandler(() => statusAnswer(round())));
  beforeWait?.(client);

  let end: HangarUpdateEnd | undefined;
  let endedAt = start;

  void waitForHangar({
    readStatus: signal => reads.track(readSelfUpdate(client, signal), signal),
    onPhase: phase => phases.push(phase),
  }).then(waited => {
    end = waited;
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

const restarted: HangarUpdateEnd = { kind: "restarted" };

/** The answers of the rounds from the start up to the minute: `answer` from `seconds` on, `before` until then. */
function from(seconds: number, before: Answer, answer: Answer): Answer[] {
  return [...Array<Answer>(seconds / 2 - 1).fill(before), answer];
}

// One test per case of the family of decision 1, revised: each round reads `/self-update` alone.
describe("waitForHangar", () => {
  it("1. reloads for a new image, the restart seen", async () => {
    const waited = await waitThrough([oldRunning, "refused", newRunning, newSucceeded]);

    expect(waited).toEqual({ end: restarted, seconds: 6, phases: ["away"] });
  });

  it("2. reloads for a new image, the restart between two reads", async () => {
    expect(await waitThrough([oldRunning, newSucceeded])).toEqual({ end: restarted, seconds: 4, phases: [] });
  });

  it("3. reloads once the new server is up, its relay not exited yet", async () => {
    expect(await waitThrough([oldRunning, newRunning])).toEqual({ end: restarted, seconds: 4, phases: [] });
  });

  it("4. says Hangar is up to date when the image did not change", async () => {
    expect(await waitThrough([oldRunning, oldSucceeded])).toEqual({
      end: { kind: "up_to_date" },
      seconds: 4,
      phases: [],
    });
  });

  it("5. says the update failed when the pull failed", async () => {
    expect(await waitThrough([oldRunning, oldFailed])).toEqual({ end: { kind: "failed" }, seconds: 4, phases: [] });
  });

  it("6. takes a proxy's 502 for Hangar away, then reloads for the new server", async () => {
    expect(await waitThrough(["bad_gateway", newSucceeded])).toEqual({ end: restarted, seconds: 4, phases: ["away"] });
  });

  it("7. takes a proxy's HTML pages, a 404 and a 200, for Hangar away, then reloads for the new server", async () => {
    const waited = await waitThrough(["html_not_found", "html_page", newSucceeded]);

    expect(waited).toEqual({ end: restarted, seconds: 6, phases: ["away"] });
  });

  it("8. reloads when one read is the old server's and the next the new one's, a proxy holding the first", async () => {
    const waited = await waitThrough([oldRunning, { after: 1500, view: oldRunning }, newSucceeded]);

    expect(waited).toEqual({ end: restarted, seconds: 7.5, phases: [] });
  });

  it("9. reloads when the old server, held by a proxy across the restart, answered late that the relay runs", async () => {
    const waited = await waitThrough([{ after: 1900, view: oldRunning }, newSucceeded]);

    expect(waited).toEqual({ end: restarted, seconds: 5.9, phases: [] });
  });

  it("10. says Hangar is up to date on a slow server, 900 ms a read", async () => {
    const waited = await waitThrough([
      { after: 900, view: oldRunning },
      { after: 900, view: oldSucceeded },
    ]);

    expect(waited).toEqual({ end: { kind: "up_to_date" }, seconds: 5.8, phases: [] });
  });

  it("11. says the update failed on a slow server, 900 ms a read", async () => {
    const waited = await waitThrough([{ after: 900, view: oldFailed }]);

    expect(waited).toEqual({ end: { kind: "failed" }, seconds: 2.9, phases: [] });
  });

  it("12. reloads for a slow new server, 1.5 s a read", async () => {
    const waited = await waitThrough(["refused", { after: 1500, view: newSucceeded }]);

    expect(waited).toEqual({ end: restarted, seconds: 5.5, phases: ["away"] });
  });

  it("13. says the update failed after a read of it that failed once, with a 500", async () => {
    const waited = await waitThrough([oldRunning, "server_error", oldFailed]);

    expect(waited).toEqual({ end: { kind: "failed" }, seconds: 6, phases: ["away"] });
    expect(console.error).toHaveBeenCalledWith("waiting for Hangar's update", expect.any(ApiError));
  });

  it("14. reads again after a read that never answered, which the round's 2 seconds cut", async () => {
    const waited = await waitThrough(["hangs", oldSucceeded]);

    expect(waited).toEqual({ end: { kind: "up_to_date" }, seconds: 6, phases: ["away"] });
  });

  it("15. ends a minute after the start when Hangar never comes back", async () => {
    const waited = await waitThrough([oldRunning, "refused"]);

    expect(waited).toEqual({ end: { kind: "timed_out" }, seconds: 60, phases: ["away"] });
  });

  it("16. ends a minute after the start when the pull hangs", async () => {
    expect(await waitThrough([oldRunning])).toEqual({ end: { kind: "still_running" }, seconds: 60, phases: [] });
  });

  it("17. reloads for a server older than the page, rolled back to, whose view has no run", async () => {
    const waited = await waitThrough([oldRunning, "refused", "older"]);

    expect(waited).toEqual({ end: restarted, seconds: 6, phases: ["away"] });
  });

  it("18. stops waiting once the session is gone, the sign-in page taking over", async () => {
    const onSignedOut = vi.fn();
    const waited = await waitThrough(["refused", "unauthorized"], { onSignedOut });

    expect(waited).toEqual({ end: { kind: "signed_out" }, seconds: 4, phases: ["away"] });
    expect(onSignedOut).toHaveBeenCalledOnce();
  });

  it("takes JSON that is no view of the update for Hangar away, and says so in the console", async () => {
    const waited = await waitThrough(["no_view", newSucceeded]);

    expect(waited).toEqual({ end: restarted, seconds: 4, phases: ["away"] });
    expect(console.error).toHaveBeenCalledWith(
      "waiting for Hangar's update",
      "an answer that is no view of the update",
      { version: "2.0.0" },
    );
  });

  it("takes an outcome a later server sends, which this page does not know, for an update that runs", async () => {
    const waited = await waitThrough(["unknown_outcome", oldSucceeded]);

    expect(waited).toEqual({ end: { kind: "up_to_date" }, seconds: 4, phases: [] });
  });

  it("says how the update ended when its relay ended before the first read", async () => {
    expect(await waitThrough([oldSucceeded])).toEqual({ end: { kind: "up_to_date" }, seconds: 2, phases: [] });
  });

  it("waits on while no relay is left, to the minute", async () => {
    const waited = await waitThrough([{ state: "ready", image, run: null }]);

    expect(waited).toEqual({ end: { kind: "still_running" }, seconds: 60, phases: [] });
  });

  it("ends at the minute even while a read waits for its answer", async () => {
    expect(await waitThrough(from(58, oldRunning, "hangs"))).toEqual({
      end: { kind: "timed_out" },
      seconds: 60,
      phases: ["away"],
    });
  });

  it("ends at the minute even when slow reads put the rounds off it", async () => {
    // A round every 3.5 seconds: the last read, at 58, answers at 59.5, and the wait ends at the minute, not at 61.5.
    const waited = await waitThrough([{ after: 1500, view: oldRunning }]);

    expect(waited).toEqual({ end: { kind: "still_running" }, seconds: 60, phases: [] });
  });

  it("never fails the card's read with the wait's, and shows on it what the wait read", async () => {
    const card = settingsQueries.selfUpdate().queryKey;
    const states: (string | undefined)[] = [];
    let client: ReturnType<typeof createQueryClient> | undefined;

    const waited = await waitThrough([oldRunning, "server_error", "no_view", oldSucceeded], {
      beforeWait: page => {
        client = page;
        page.setQueryData(card, oldRunning);
        page.getQueryCache().subscribe(() => states.push(page.getQueryState(card)?.status));
      },
    });

    expect(waited).toEqual({ end: { kind: "up_to_date" }, seconds: 8, phases: ["away"] });
    expect(states).not.toContain("error");
    expect(client?.getQueryData(card)).toEqual(oldSucceeded);
  });

  it("waits on through a reason a later server sends, and never shows it on the card, which has no words for it", async () => {
    const card = settingsQueries.selfUpdate().queryKey;
    const shown: unknown[] = [];

    const waited = await waitThrough(["unknown_reason", "unknown_outcome", oldSucceeded], {
      beforeWait: page => {
        page.setQueryData(card, oldRunning);
        page.getQueryCache().subscribe(() => shown.push(page.getQueryData(card)));
      },
    });

    expect(waited).toEqual({ end: { kind: "up_to_date" }, seconds: 6, phases: [] });
    // The card showed what it had, then the end the wait read, and nothing of the views it has no words for.
    expect(shown.length).toBeGreaterThan(0);

    for (const view of shown) {
      expect([oldRunning, oldSucceeded]).toContainEqual(view);
    }
  });

  it("reads the update's state anew rather than joining a read the start made, which retries a 500", async () => {
    // The start's read, at once, fails, and is retried after 1 then 2 seconds, the second time on its success.
    const waited = await waitThrough(["server_error", oldSucceeded], {
      beforeWait: client => void client.prefetchQuery(settingsQueries.selfUpdate()),
    });

    expect(waited).toEqual({ end: { kind: "up_to_date" }, seconds: 4, phases: ["away"] });
  });
});

describe("hangarUpdateAfterReload", () => {
  /** How the update ended, the new server answering each read with the next of `answers`, the last going on. */
  async function afterReload(answers: readonly unknown[]) {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    vi.spyOn(console, "error").mockImplementation(() => {});

    const start = Date.now();
    let reads = 0;
    let said: unknown = "pending";
    let endedAt = start;

    void hangarUpdateAfterReload(async () => {
      const answer = answers[Math.min(reads, answers.length - 1)];

      reads += 1;

      if (answer instanceof Error) {
        throw answer;
      }

      return answer;
    }).then(outcome => {
      said = outcome;
      endedAt = Date.now();
    });

    while (said === "pending") {
      await vi.advanceTimersByTimeAsync(1000);
    }

    return { said, reads, seconds: (endedAt - start) / 1000 };
  }

  it("says Hangar was updated only when the update created the server that answers, and succeeded", async () => {
    expect(await afterReload([newSucceeded])).toEqual({ said: "updated", reads: 1, seconds: 0 });
    expect(await afterReload([oldSucceeded])).toEqual({ said: undefined, reads: 1, seconds: 0 });
  });

  it("says the update failed when its relay failed", async () => {
    expect(await afterReload([newFailed])).toEqual({ said: "failed", reads: 1, seconds: 0 });
    expect(await afterReload([oldFailed])).toEqual({ said: "failed", reads: 1, seconds: 0 });
  });

  it("reads again while the relay still exits", async () => {
    expect(await afterReload([newRunning, newRunning, newSucceeded])).toEqual({
      said: "updated",
      reads: 3,
      seconds: 4,
    });
  });

  it("says nothing of a server that cannot tell, one with no run or no relay left", async () => {
    expect(await afterReload([{ state: "ready", image }])).toEqual({ said: undefined, reads: 1, seconds: 0 });
    expect(await afterReload([{ state: "ready", image, run: null }])).toEqual({
      said: undefined,
      reads: 1,
      seconds: 0,
    });
  });

  it("says nothing once the session is gone", async () => {
    expect(await afterReload([new ApiError(401)])).toEqual({ said: undefined, reads: 1, seconds: 0 });
  });

  it("says nothing when no relay ended within 10 seconds, or no read answered", async () => {
    expect(await afterReload([newRunning])).toMatchObject({ said: undefined, seconds: 10 });
    expect(await afterReload([new Error("no answer")])).toMatchObject({ said: undefined, seconds: 10 });
    expect(await afterReload([{ version: "2.0.0" }])).toMatchObject({ said: undefined, seconds: 10 });
  });
});
