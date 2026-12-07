import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { http } from "msw";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  getServicesGluetunQueryKey,
  type Change,
  type Follow,
  type GluetunData,
  type ProjectDetail,
  type ProjectSummary,
  type ShownCardOutput,
  type ShownVersion,
  type StatsFrame,
  type SwarmView,
  type WidgetPlacement,
} from "#libs/api";
import {
  getBackupsStatusMockHandler,
  getComposeBatchesMockHandler,
  getDockerOverviewMockHandler,
  getDockerProjectMockHandler,
  getDockerProjectsMockHandler,
  getServicesFrigateMockHandler,
  getServicesGluetunMockHandler,
  getSwarmViewMockHandler,
  getWidgetsPlacementsMockHandler,
} from "#libs/api/mock";
import {
  countCalls,
  feed,
  followFeed,
  network,
  problem,
  unauthorized,
  versioned,
  type FollowFeed,
} from "#mock/network.ts";
import { followed, renderAt, tell } from "#mock/page.tsx";
import type { Shown, Told } from "#modules/common/api/follow-queries.ts";

const placements: WidgetPlacement[] = [
  { key: "clock-1", type: "clock", column: 1, link: null },
  { key: "docker-general-stats-1", type: "docker-general-stats", column: 1, link: null },
  { key: "gluetun-vpn-status-1", type: "gluetun-vpn-status", column: 2, link: null },
  { key: "frigate-events-1", type: "frigate-events", column: 3, link: null },
];

const gluetunCard = {
  service: "gluetun",
  widget: "gluetun-vpn-status-1",
  read: { publicIp: true },
} as const satisfies ShownCardOutput;

const frigateCard = {
  service: "frigate",
  widget: "frigate-events-1",
  read: { stats: true, events: 5 },
} as const satisfies ShownCardOutput;

/** The cards of `placements` as the stream is told them: each read as its card asks it, in one order. */
const followedCards = [frigateCard, gluetunCard];

/** What a page that shows no card and no swarm follows: what the server tells every stream. */
const nothingOfItsOwn: Follow = { cards: [], swarm: false };

/** The values the server keeps, as the test names them. */
type Value = "containers" | "images" | "overview" | "batches" | "swarm" | "gluetun" | "frigate";

/**
 * The server the page follows, as the test changes it: the version of each value it keeps, a hash of its content in
 * the server, here the content itself, `null` while it serves none. Gluetun's is the city its VPN comes out in, which
 * its card shows, and the apps list one app per change of the containers. Each read answers what it holds as it is
 * asked, with the version of each value it was built from, and each stream opens with the version of each value.
 */
function server() {
  const now: Record<Value, string | null> = {
    containers: "c1",
    images: "i1",
    overview: "o1",
    batches: "b1",
    swarm: "s1",
    gluetun: "Amsterdam",
    frigate: "f1",
  };

  /** Whether Hangar is down, as it restarts: every read and every stream it is asked for fails with a 502. */
  const outage = { isDown: false };

  const valueOf = (shown: Shown): Value =>
    shown.kind !== "card" ? shown.kind : shown.widget === gluetunCard.widget ? "gluetun" : "frigate";

  const named = (value: Value) =>
    value === "gluetun"
      ? ({ kind: "card", ...gluetunCard } as const)
      : value === "frigate"
        ? ({ kind: "card", ...frigateCard } as const)
        : ({ kind: value } as const);

  /** Each value of `values` at the version the server keeps; throws for one it serves none of. */
  const versionsOf = (...values: Value[]): ShownVersion[] =>
    values.map(value => {
      const version = now[value];

      if (outage.isDown) {
        throw problem(502, "Hangar is restarting");
      }

      if (version === null) {
        throw problem(502, `${value} is not served`);
      }

      return { ...named(value), version };
    });

  return {
    now,
    outage,
    /** What the server says of `shown` as a stream opens: whether it serves it, and the version it keeps. */
    stateOf: (shown: Shown): Told => ({ failing: now[valueOf(shown)] === null, version: now[valueOf(shown)] }),
    /** What the stream tells as `value` changes, or as its route starts or stops failing. */
    change: (value: Value): Change => ({ ...named(value), failing: now[value] === null, version: now[value] }),
    gluetun: () => {
      const [version] = versionsOf("gluetun");

      return versioned(exitIn(version?.version ?? ""), version ? [version] : []);
    },
    frigate: () =>
      versioned({ stats: { cameraCount: 2, detectionFps: 4, detectors: [] }, events: [] }, versionsOf("frigate")),
    projects: () => {
      const versions = versionsOf("containers", "images");
      const count = Number(now.containers?.slice(1) ?? 0) - 1;

      return versioned(
        Array.from({ length: count }, (_, index) => app(`app-${index + 1}`)),
        versions,
      );
    },
    project: () =>
      versioned<ProjectDetail>({ summary: app("app-1"), services: [] }, versionsOf("containers", "images")),
    overview: () =>
      versioned(
        {
          version: "29.0.1",
          memory: 16_000_000_000,
          containers: { total: 12, running: 10, stopped: 2 },
          images: { total: 20, unused: 3 },
          volumes: { total: 8, inUse: 6, unused: 2 },
        },
        versionsOf("overview"),
      ),
    batches: () => versioned([], versionsOf("batches")),
    // The server's swarm read lists the swarm's version alone: it reads no containers.
    swarm: () => versioned<SwarmView>({ state: "inactive" }, versionsOf("swarm")),
  };
}

type Server = ReturnType<typeof server>;

/** Where gluetun says the VPN comes out, in `city`. */
function exitIn(city: string): GluetunData {
  return { publicIp: { publicIp: "203.0.113.7", city, country: "Netherlands" } };
}

/** An installed app, running. */
function app(name: string): ProjectSummary {
  return {
    name,
    icon: null,
    category: null,
    status: "running",
    serviceCount: 1,
    runningCount: 1,
    unhealthyCount: 0,
    containerIds: [`${name}-1`],
    updateAvailable: false,
  };
}

/**
 * A read the test holds: what `answer` gives as it is called, sent once the test calls `release`, while `isHeld`. A
 * read that the server answers is built from what it holds as it is asked.
 */
function heldAnswer<T>(answer: () => T) {
  const held = { isHeld: false, release: () => {} };

  const resolver = async () => {
    const value = answer();

    if (held.isHeld) {
      await new Promise<void>(resolve => {
        held.release = resolve;
      });
    }

    return value;
  };

  return { held, resolver };
}

/**
 * What the dashboard of `shown`, `/apps`, an app's page and `/cluster` read from `values`, the follow stream that opens
 * with their versions, and the calls counted, by `METHOD /path`, from the start.
 */
function pages(shown: WidgetPlacement[] = placements, values: Server = server()) {
  const calls = countCalls();
  const follow = followFeed(values.stateOf);

  network.use(
    // Down, the server refuses every stream; up, the stream that follows answers.
    http.post("*/api/follow", () => (values.outage.isDown ? problem(502, "Hangar is restarting") : undefined)),
    follow.handler,
    getWidgetsPlacementsMockHandler(shown),
    getServicesGluetunMockHandler(values.gluetun),
    getServicesFrigateMockHandler(values.frigate),
    getDockerOverviewMockHandler(values.overview),
    getDockerProjectsMockHandler(values.projects),
    getDockerProjectMockHandler(values.project),
    getBackupsStatusMockHandler({ plan: null, archives: [], run: null }),
    getSwarmViewMockHandler(values.swarm),
    getComposeBatchesMockHandler(values.batches),
    feed<StatsFrame>("/api/docker/stats").handler,
  );

  return { calls, follow, values };
}

/** The reads the dashboard made, of each card and of Docker's host and apps, in that order. */
function dashboardReads(calls: (call: string) => number): number[] {
  return [
    calls("GET /api/services/gluetun/gluetun-vpn-status-1"),
    calls("GET /api/services/frigate/frigate-events-1"),
    calls("GET /api/docker/overview"),
    calls("GET /api/docker/apps"),
  ];
}

/** The dashboard, once its stream follows its cards: opened as the frame mounts, then again as they do. */
async function dashboardFollowed(follow: FollowFeed) {
  const router = renderAt("/");

  await followed(follow, 2);
  expect(follow.bodies.at(-1)).toEqual({ cards: followedCards, swarm: false });

  return router;
}

/**
 * Hangar down while the page shows something else, past the reads' 15 seconds, then `back`, whose reads fail, each
 * tried again as its query says, then Hangar up again with every value as it was: its stream, lost with it, opens again
 * with the versions it told before.
 */
async function outage(values: Server, follow: FollowFeed, back: () => Promise<void>, failed: () => Promise<unknown>) {
  values.outage.isDown = true;
  act(() => follow.end());
  await act(() => vi.advanceTimersByTimeAsync(16_000));
  await back();
  await act(() => vi.advanceTimersByTimeAsync(8_000));
  await failed();

  const opened = follow.bodies.length;

  values.outage.isDown = false;
  await act(() => vi.advanceTimersByTimeAsync(30_000));
  await followed(follow, opened + 1);
}

/** Gives the page time to read what it would read: a read with no answer held takes a few milliseconds. */
async function settle() {
  await act(() => new Promise(resolve => setTimeout(resolve, 50)));
}

/** The card whose header says `title`. */
function card(title: string): HTMLElement {
  const header = screen.getByText(title.toUpperCase());
  const found = header.closest<HTMLElement>("[data-slot=card]")?.parentElement;

  if (!found) {
    throw new Error(`no card says ${title}`);
  }

  return found;
}

/** Says the tab is hidden, or shown, as the browser does: to the document, and to TanStack's focus watcher. */
function setHidden(isHidden: boolean) {
  Object.defineProperty(document, "hidden", { configurable: true, get: () => isHidden });
  Object.defineProperty(document, "visibilityState", {
    configurable: true,
    get: () => (isHidden ? "hidden" : "visible"),
  });

  document.dispatchEvent(new Event("visibilitychange", { bubbles: true }));
}

/** Says the network is gone, or back, as the browser does: to TanStack's network watcher. */
function setOffline(isOffline: boolean) {
  window.dispatchEvent(new Event(isOffline ? "offline" : "online"));
}

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  setHidden(false);
  setOffline(false);
});

describe("useFollowChanges", () => {
  it("opens the stream with no card as the frame mounts, again with each card the dashboard shows, then with the swarm on /cluster", async () => {
    const { follow } = pages();
    const router = await dashboardFollowed(follow);

    // The frame opens it as it mounts, before the dashboard has read where its cards go.
    expect(follow.bodies).toEqual([nothingOfItsOwn, { cards: followedCards, swarm: false }]);

    await act(() => router.navigate({ to: "/cluster" }));

    await followed(follow, 3);
    expect(follow.bodies.at(-1)).toEqual({ cards: [], swarm: true });
  });

  it("follows a card shown twice once", async () => {
    const twice: WidgetPlacement = { key: "gluetun-vpn-status-1", type: "gluetun-vpn-status", column: 3, link: null };
    const { follow } = pages([...placements, twice]);

    await dashboardFollowed(follow);

    expect(follow.bodies).toEqual([nothingOfItsOwn, { cards: followedCards, swarm: false }]);
  });

  it("follows the first 100 cards of a dashboard that shows more, as the server refuses a body with more", async () => {
    const many = Array.from({ length: 101 }, (_, index): WidgetPlacement => {
      const key = `gluetun-${String(index).padStart(3, "0")}`;

      return { key, type: "gluetun-vpn-status", column: 2, link: null };
    });

    const { follow } = pages(many);

    renderAt("/");

    await waitFor(() => expect(follow.bodies).toHaveLength(2), { timeout: 5_000 });

    expect(follow.bodies.at(-1)).toEqual({
      cards: many.slice(0, 100).map(({ key }) => ({ service: "gluetun", widget: key, read: { publicIp: true } })),
      swarm: false,
    });
  });

  it("reads the apps once over /apps, the dashboard and /apps again within 15 seconds, the stream opened for each", async () => {
    const { calls, follow } = pages();
    const router = renderAt("/apps");

    await followed(follow, 1);
    await act(() => router.navigate({ to: "/" }));
    await followed(follow, 2);
    await screen.findByText(/Amsterdam/);
    await act(() => router.navigate({ to: "/apps" }));
    await followed(follow, 3);
    await settle();

    expect([calls("GET /api/docker/apps"), calls("GET /api/docker/overview")]).toEqual([1, 1]);
  });

  it("reads again what each change makes stale, and nothing else", async () => {
    const { calls, follow, values } = pages();

    await dashboardFollowed(follow);
    await screen.findByText(/Amsterdam/);
    expect(dashboardReads(calls)).toEqual([1, 1, 1, 1]);

    values.now.gluetun = "Utrecht";
    await tell(follow, values.change("gluetun"));
    await waitFor(() => expect(dashboardReads(calls)).toEqual([2, 1, 1, 1]));

    values.now.overview = "o2";
    await tell(follow, values.change("overview"));
    await waitFor(() => expect(dashboardReads(calls)).toEqual([2, 1, 2, 1]));

    values.now.containers = "c2";
    await tell(follow, values.change("containers"));
    await waitFor(() => expect(dashboardReads(calls)).toEqual([2, 1, 2, 2]));

    // The dashboard shows no batch and no swarm.
    values.now.batches = "b2";
    values.now.swarm = "s2";
    await tell(follow, values.change("batches"), values.change("swarm"));
    await settle();
    expect(dashboardReads(calls)).toEqual([2, 1, 2, 2]);
  });

  it("reads the swarm once as /cluster loads and its stream opens, again as it changes, and not as the containers do", async () => {
    const { calls, follow, values } = pages();

    renderAt("/cluster");
    await followed(follow, 2);
    expect(follow.bodies.at(-1)).toEqual({ cards: [], swarm: true });
    await settle();
    expect(calls("GET /api/docker/swarm")).toBe(1);

    values.now.containers = "c2";
    await tell(follow, values.change("containers"));
    await settle();
    expect(calls("GET /api/docker/swarm")).toBe(1);

    values.now.swarm = "s2";
    await tell(follow, values.change("swarm"));
    await waitFor(() => expect(calls("GET /api/docker/swarm")).toBe(2));
  });

  it("marks a card whose route fails and reads nothing, then reads it again with no mark once it serves", async () => {
    const { calls, follow, values } = pages();

    await dashboardFollowed(follow);
    await screen.findByText("Your VPN is connected!");

    values.now.gluetun = null;
    await tell(follow, values.change("gluetun"));

    expect(await within(card("Gluetun")).findByRole("status")).toHaveProperty("textContent", "Disconnected");
    expect(within(card("Frigate")).queryByRole("status")).toBeNull();
    // Its last value stays beside the mark.
    expect(screen.getByText(/Amsterdam/)).toBeDefined();
    expect(dashboardReads(calls)).toEqual([1, 1, 1, 1]);

    values.now.gluetun = "Utrecht";
    await tell(follow, values.change("gluetun"));

    await waitFor(() => expect(within(card("Gluetun")).queryByRole("status")).toBeNull());
    expect(await screen.findByText(/Utrecht/)).toBeDefined();
    expect(dashboardReads(calls)).toEqual([2, 1, 1, 1]);
  });

  it("marks the Docker card while the server serves none of its host or its apps", async () => {
    const { follow, values } = pages();

    await dashboardFollowed(follow);
    await screen.findByText("Docker 29.0.1");

    values.now.images = null;
    await tell(follow, values.change("images"));
    expect(await within(card("Local")).findByRole("status")).toHaveProperty("textContent", "Disconnected");

    values.now.images = "i1";
    await tell(follow, values.change("images"));
    await waitFor(() => expect(within(card("Local")).queryByRole("status")).toBeNull());
  });

  it("closes the stream while the tab is hidden, and opens it again once shown", async () => {
    const { follow } = pages();

    await dashboardFollowed(follow);

    act(() => setHidden(true));
    await waitFor(() => expect(follow.isLastOpen()).toBe(false));

    act(() => setHidden(false));
    await followed(follow, 3);
    expect(follow.isLastOpen()).toBe(true);
    expect(follow.bodies).toEqual([nothingOfItsOwn, ...Array(2).fill({ cards: followedCards, swarm: false })]);
  });

  it("goes to sign in when the server refuses the stream with a 401, and does not connect it again", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });

    const { calls } = pages();

    network.use(http.post("*/api/follow", () => unauthorized()));

    const router = renderAt("/apps");

    await waitFor(() => expect(router.state.location.pathname).toBe("/login"));
    await act(() => vi.advanceTimersByTimeAsync(60_000));

    expect(calls("POST /api/follow")).toBe(1);
  });

  it("marks what the page shows, and posts its body no more, when the server refuses it with another 4xx", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });

    const { calls } = pages();

    network.use(http.post("*/api/follow", () => problem(422, "the body names a read the server does not take")));
    renderAt("/apps");

    expect(await screen.findByText("Disconnected")).toBeDefined();
    await act(() => vi.advanceTimersByTimeAsync(60_000));
    expect(calls("POST /api/follow")).toBe(1);
  });

  it("posts its body again after a second when a proxy answers a 429, as for a lost stream, and marks nothing", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });

    const { calls, follow } = pages();
    let isLimited = true;

    network.use(http.post("*/api/follow", () => (isLimited ? problem(429, "too many requests") : undefined)));
    renderAt("/apps");

    await waitFor(() => expect(calls("POST /api/follow")).toBe(1));
    isLimited = false;
    await act(() => vi.advanceTimersByTimeAsync(1_000));

    await followed(follow, 1);
    await settle();
    expect(calls("POST /api/follow")).toBe(2);
    expect(screen.queryByText("Disconnected")).toBeNull();
  });
});

// The family of a notice and a read that cross (#281's study, `versions/decision.md`): one case each, the reads counted
// and the value the page ends on checked. Each fails without the comparison of the versions, with either an
// invalidation at each event, which reads again at every opening, or the state of an opening reading nothing.
describe("useFollowChanges, a read and a notice that cross", () => {
  it("0. reads each value once as a dashboard loads, and no Docker read again with no change in a minute", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });

    const { calls, follow } = pages();

    await dashboardFollowed(follow);
    await screen.findByText(/Amsterdam/);
    await act(() => vi.advanceTimersByTimeAsync(60_000));

    expect(dashboardReads(calls)).toEqual([1, 1, 1, 1]);
  });

  it("1. reads a value that changed before its first read once", async () => {
    const values = server();

    values.now.gluetun = "Utrecht";

    const { calls, follow } = pages(placements, values);

    await dashboardFollowed(follow);
    await screen.findByText(/Utrecht/);
    await settle();

    expect(dashboardReads(calls)).toEqual([1, 1, 1, 1]);
  });

  it("2. reads again a value told changed during its first read, once that read ends", async () => {
    const values = server();
    const gluetun = heldAnswer(values.gluetun);
    const { calls, follow } = pages(placements, values);

    gluetun.held.isHeld = true;
    network.use(getServicesGluetunMockHandler(gluetun.resolver));
    renderAt("/");
    await followed(follow, 2);
    await waitFor(() => expect(dashboardReads(calls)[0]).toBe(1));

    // The card changes while its first read, which has no data yet, runs.
    gluetun.held.isHeld = false;
    values.now.gluetun = "Utrecht";
    await tell(follow, values.change("gluetun"));
    act(() => gluetun.held.release());

    expect(await screen.findByText(/Utrecht/)).toBeDefined();
    await settle();
    expect(dashboardReads(calls)).toEqual([2, 1, 1, 1]);
  });

  it("3. reads again a value that changed between its read and the stream's opening, by the state it opens with", async () => {
    const values = server();
    const { calls, follow } = pages(placements, values);
    let isFirst = true;

    // The card's first read answers Amsterdam, and the server keeps Utrecht by the time the stream opens with it.
    values.now.gluetun = "Utrecht";
    network.use(
      getServicesGluetunMockHandler(() => {
        if (isFirst) {
          isFirst = false;

          return versioned(exitIn("Amsterdam"), [{ kind: "card", ...gluetunCard, version: "Amsterdam" }]);
        }

        return values.gluetun();
      }),
    );

    await dashboardFollowed(follow);

    expect(await screen.findByText(/Utrecht/)).toBeDefined();
    await settle();
    expect(dashboardReads(calls)).toEqual([2, 1, 1, 1]);
  });

  it("4. reads an app's page again as it opens when the containers changed during its prefetch, as its link was hovered", async () => {
    const values = server();
    const project = heldAnswer(values.project);
    const { calls, follow } = pages(placements, values);

    values.now.containers = "c2";
    network.use(getDockerProjectMockHandler(project.resolver));
    renderAt("/apps");
    await followed(follow, 1);

    const link = await screen.findByRole("link", { name: "app-1" });

    // The prefetch, which no page observes, runs as the containers change.
    project.held.isHeld = true;
    fireEvent.mouseEnter(link);
    await waitFor(() => expect(calls("GET /api/docker/apps/app-1")).toBe(1));
    project.held.isHeld = false;
    values.now.containers = "c3";
    await tell(follow, values.change("containers"));
    act(() => project.held.release());
    await settle();

    fireEvent.click(link);

    await waitFor(() => expect(calls("GET /api/docker/apps/app-1")).toBe(2));
    await settle();
    expect(calls("GET /api/docker/apps/app-1")).toBe(2);
  });

  it("5. ends on the server's last value when a change comes while a read of an earlier one runs", async () => {
    const values = server();
    const gluetun = heldAnswer(values.gluetun);
    const { calls, follow } = pages(placements, values);

    network.use(getServicesGluetunMockHandler(gluetun.resolver));
    await dashboardFollowed(follow);
    await screen.findByText(/Amsterdam/);

    // A read of Rotterdam that answers after the card changed again.
    gluetun.held.isHeld = true;
    values.now.gluetun = "Rotterdam";
    await tell(follow, values.change("gluetun"));
    await waitFor(() => expect(dashboardReads(calls)[0]).toBe(2));

    gluetun.held.isHeld = false;
    values.now.gluetun = "Utrecht";
    await tell(follow, values.change("gluetun"));
    act(() => gluetun.held.release());

    expect(await screen.findByText(/Utrecht/)).toBeDefined();
    await settle();
    expect(screen.getByText(/Utrecht/)).toBeDefined();
    expect(dashboardReads(calls)).toEqual([3, 1, 1, 1]);
  });

  it("6. reads again, once the stream is back after a loss, the one value that changed meanwhile", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });

    const { calls, follow, values } = pages();

    await dashboardFollowed(follow);
    await screen.findByText(/Amsterdam/);

    act(() => follow.end());
    await waitFor(() => expect(follow.isLastOpen()).toBe(false));
    // What changes while the stream is lost is in no event: the state it opens with again says it.
    values.now.gluetun = "Utrecht";
    await act(() => vi.advanceTimersByTimeAsync(1_000));
    await followed(follow, 3);

    expect(await screen.findByText(/Utrecht/)).toBeDefined();
    await act(() => vi.advanceTimersByTimeAsync(50));
    expect(dashboardReads(calls)).toEqual([2, 1, 1, 1]);
  });

  it("6b. reads nothing again, once the stream is back a second after a loss, when nothing changed", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });

    const { calls, follow } = pages();

    await dashboardFollowed(follow);
    await screen.findByText(/Amsterdam/);

    act(() => follow.end());
    await waitFor(() => expect(follow.isLastOpen()).toBe(false));
    await act(() => vi.advanceTimersByTimeAsync(1_000));
    await followed(follow, 3);
    expect(follow.isLastOpen()).toBe(true);
    await act(() => vi.advanceTimersByTimeAsync(50));

    expect(follow.bodies).toHaveLength(3);
    expect(dashboardReads(calls)).toEqual([1, 1, 1, 1]);
  });

  it("7. reads again, once the tab is shown again past 15 seconds, the one value that changed while it was hidden", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });

    const { calls, follow, values } = pages();

    await dashboardFollowed(follow);
    await screen.findByText(/Amsterdam/);

    act(() => setHidden(true));
    await waitFor(() => expect(follow.isLastOpen()).toBe(false));
    values.now.overview = "o2";
    // Every read the page shows is stale by then: TanStack would read each again as the tab is shown.
    await act(() => vi.advanceTimersByTimeAsync(16_000));
    act(() => setHidden(false));
    await followed(follow, 3);

    await waitFor(() => expect(dashboardReads(calls)).toEqual([1, 1, 2, 1]));
    await act(() => vi.advanceTimersByTimeAsync(50));
    expect(dashboardReads(calls)).toEqual([1, 1, 2, 1]);
  });

  it("7b. reads again, once the network is back past 15 seconds, the one value that changed while it was gone", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });

    const { calls, follow, values } = pages();

    await dashboardFollowed(follow);
    await screen.findByText(/Amsterdam/);

    // The stream is lost with the network, and connected again a second later.
    act(() => setOffline(true));
    act(() => follow.end());
    values.now.overview = "o2";
    await act(() => vi.advanceTimersByTimeAsync(16_000));
    await followed(follow, 3);
    // Every read the page shows is stale by then: TanStack would read each again as the network is back.
    act(() => setOffline(false));

    await waitFor(() => expect(dashboardReads(calls)).toEqual([1, 1, 2, 1]));
    await act(() => vi.advanceTimersByTimeAsync(50));
    expect(dashboardReads(calls)).toEqual([1, 1, 2, 1]);
  });

  it("8. reads again a value that changed as the stream opened again for another page, by the state it opens with", async () => {
    const { calls, follow, values } = pages();
    const router = await dashboardFollowed(follow);

    await screen.findByText(/Amsterdam/);

    // An app installed between the dashboard's stream and /apps's, which no event tells.
    values.now.containers = "c2";
    await act(() => router.navigate({ to: "/apps" }));
    await followed(follow, 3);

    expect(await screen.findByText("app-1")).toBeDefined();
    await settle();
    expect(calls("GET /api/docker/apps")).toBe(2);
  });

  it("9. reads a read made of two values once as both change, and each read one value makes stale", async () => {
    const { calls, follow, values } = pages();
    const router = await dashboardFollowed(follow);

    await screen.findByText(/Amsterdam/);

    // The apps are made of the containers and the images.
    values.now.containers = "c2";
    values.now.images = "i2";
    await tell(follow, values.change("containers"), values.change("images"));
    await waitFor(() => expect(dashboardReads(calls)).toEqual([1, 1, 1, 2]));

    // The containers make an app stale too, which its page shows, and the apps it no longer shows.
    await act(() => router.navigate({ to: "/apps/$project", params: { project: "app-1" } }));
    await followed(follow, 3);
    await waitFor(() => expect(calls("GET /api/docker/apps/app-1")).toBe(1));
    values.now.containers = "c3";
    await tell(follow, values.change("containers"));
    await waitFor(() => expect(calls("GET /api/docker/apps/app-1")).toBe(2));
    await settle();
    expect(calls("GET /api/docker/apps")).toBe(2);

    // Shown again, the dashboard reads the apps it holds stale.
    await act(() => router.navigate({ to: "/" }));
    await waitFor(() => expect(calls("GET /api/docker/apps")).toBe(3));
    await settle();
    expect(dashboardReads(calls)).toEqual([1, 1, 1, 3]);
    expect(calls("GET /api/docker/apps/app-1")).toBe(2);
  });

  it("10. reads a card whose route failed from its first read once it serves, and nothing while it fails", async () => {
    const values = server();

    values.now.gluetun = null;

    const { calls, follow } = pages(placements, values);

    await dashboardFollowed(follow);
    await waitFor(() => expect(within(card("Gluetun")).getByRole("status")).toBeDefined());
    await settle();
    expect(dashboardReads(calls)).toEqual([1, 1, 1, 1]);

    values.now.gluetun = "Utrecht";
    await tell(follow, values.change("gluetun"));

    expect(await screen.findByText(/Utrecht/)).toBeDefined();
    await settle();
    expect(dashboardReads(calls)).toEqual([2, 1, 1, 1]);
  });

  it("10b. reads again a card whose first read failed as the stream opens with the value the server loaded since", async () => {
    const values = server();
    const { calls, follow } = pages(placements, values);
    let isFirst = true;

    network.use(
      getServicesGluetunMockHandler(() => {
        if (isFirst) {
          isFirst = false;

          throw problem(502, "gluetun did not answer");
        }

        return values.gluetun();
      }),
    );

    await dashboardFollowed(follow);

    expect(await screen.findByText(/Amsterdam/)).toBeDefined();
    await settle();
    expect(dashboardReads(calls)).toEqual([2, 1, 1, 1]);
  });

  it("11. reads nothing again for a change told after a read that already holds it", async () => {
    const { calls, follow, values } = pages();

    await dashboardFollowed(follow);
    await screen.findByText(/Amsterdam/);

    values.now.gluetun = "Utrecht";
    await tell(follow, values.change("gluetun"));
    expect(await screen.findByText(/Utrecht/)).toBeDefined();

    // Told again, as a newer server would after a reload of an equal content.
    await tell(follow, values.change("gluetun"));
    await settle();
    expect(dashboardReads(calls)).toEqual([2, 1, 1, 1]);
  });

  it("12. reads a value once per change on an open page, and ends on the last", async () => {
    const { calls, follow, values } = pages();

    await dashboardFollowed(follow);
    await screen.findByText(/Amsterdam/);

    for (const city of ["Delft", "Leiden", "Haarlem", "Utrecht"]) {
      values.now.gluetun = city;
      await tell(follow, values.change("gluetun"));
      await screen.findByText(new RegExp(city));
    }

    await settle();
    expect(dashboardReads(calls)).toEqual([5, 1, 1, 1]);
  });

  it("13. reads the apps again as the stream comes back with the version they held before their read failed", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });

    const values = server();
    const { follow } = pages(placements, values);

    values.now.containers = "c2";

    const router = renderAt("/apps");

    expect(await screen.findByText("app-1")).toBeDefined();
    await act(() => router.navigate({ to: "/cluster" }));
    await followed(follow, 2);

    await outage(
      values,
      follow,
      () => act(() => router.navigate({ to: "/apps" })),
      () => screen.findByText("Could not read the apps"),
    );

    expect(await screen.findByText("app-1")).toBeDefined();
    expect(screen.queryByText("Could not read the apps")).toBeNull();
  });

  it("13b. reads an app's page again as the stream comes back with the version it held before its read failed", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });

    const values = server();
    const { follow } = pages(placements, values);

    values.now.containers = "c2";

    const router = renderAt("/apps/app-1");

    expect(await screen.findByRole("heading", { name: "app-1" })).toBeDefined();
    await act(() => router.navigate({ to: "/cluster" }));
    await followed(follow, 2);

    await outage(
      values,
      follow,
      () => act(() => router.navigate({ to: "/apps/$project", params: { project: "app-1" } })),
      () => screen.findByText("Could not read this app"),
    );

    await waitFor(() => expect(screen.queryByText("Could not read this app")).toBeNull());
    expect(screen.getByRole("heading", { name: "app-1" })).toBeDefined();
  });

  it("13c. reads the swarm again as the stream comes back with the version it held before its read failed", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });

    const values = server();
    const { follow } = pages(placements, values);
    const router = renderAt("/cluster");

    await followed(follow, 2);
    await act(() => router.navigate({ to: "/apps" }));
    await followed(follow, 3);

    await outage(
      values,
      follow,
      () => act(() => router.navigate({ to: "/cluster" })),
      () => screen.findByText("Swarm unavailable"),
    );

    await waitFor(() => expect(screen.queryByText("Swarm unavailable")).toBeNull());
  });

  it("13d. reads a card again as the stream comes back with the version it held before its read failed", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });

    const values = server();
    const { calls, follow } = pages(placements, values);
    const router = await dashboardFollowed(follow);
    const { queryClient } = router.options.context;
    const gluetun = () => queryClient.getQueryState(getServicesGluetunQueryKey(gluetunCard.widget, gluetunCard.read));

    await screen.findByText(/Amsterdam/);
    await act(() => router.navigate({ to: "/apps" }));
    await followed(follow, 3);

    await outage(
      values,
      follow,
      () => act(() => router.navigate({ to: "/" })),
      () => waitFor(() => expect(gluetun()?.status).toBe("error")),
    );

    await waitFor(() => expect(gluetun()?.status).toBe("success"));
    expect(screen.getByText(/Amsterdam/)).toBeDefined();
    expect(dashboardReads(calls)[0]).toBe(3);
  });
});
