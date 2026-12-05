import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { http } from "msw";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Change, Follow, GluetunData, ShownCard, StatsFrame, WidgetPlacement } from "#libs/api";
import {
  getComposeBatchesMockHandler,
  getDockerOverviewMockHandler,
  getDockerProjectsMockHandler,
  getServicesFrigateMockHandler,
  getServicesGluetunMockHandler,
  getSwarmViewMockHandler,
  getWidgetsPlacementsMockHandler,
} from "#libs/api/mock";
import {
  countCalls,
  feed,
  followedState,
  followFeed,
  network,
  postedFeed,
  unauthorized,
  type FollowFeed,
} from "#mock/network.ts";
import { followed, renderAt, tell } from "#mock/page.tsx";

const placements: WidgetPlacement[] = [
  { key: "clock-1", type: "clock", column: 1, link: null },
  { key: "docker-general-stats-1", type: "docker-general-stats", column: 1, link: null },
  { key: "gluetun-vpn-status-1", type: "gluetun-vpn-status", column: 2, link: null },
  { key: "frigate-events-1", type: "frigate-events", column: 3, link: null },
];

/** The cards of `placements` as the stream is told them: each read as its card asks it, in one order. */
const followedCards: ShownCard[] = [
  { service: "frigate", widget: "frigate-events-1", read: { stats: true, events: 5 } },
  { service: "gluetun", widget: "gluetun-vpn-status-1", read: { publicIp: true } },
];

/** What a page that shows no card and no swarm follows: what the server tells every stream. */
const nothingOfItsOwn: Follow = { cards: [], swarm: false };

/** Where gluetun says the VPN comes out, in `city`. */
function exitIn(city: string): GluetunData {
  return { publicIp: { publicIp: "203.0.113.7", city, country: "Netherlands" } };
}

/** An answer the test holds until it calls `release`, while `isHeld`; its value is the one asked as it was called. */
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
 * What the dashboard of `placements`, `/apps` and `/cluster` call, the follow stream the test drives, and the calls
 * counted, by `METHOD /path`, from the start.
 */
function pages(shown: WidgetPlacement[] = placements, follow: FollowFeed = followFeed()) {
  const calls = countCalls();

  network.use(
    follow.handler,
    getWidgetsPlacementsMockHandler(shown),
    getServicesGluetunMockHandler(exitIn("Amsterdam")),
    getServicesFrigateMockHandler({ stats: { cameraCount: 2, detectionFps: 4, detectors: [] }, events: [] }),
    getDockerOverviewMockHandler({
      version: "29.0.1",
      memory: 16_000_000_000,
      containers: { total: 12, running: 10, stopped: 2 },
      images: { total: 20, unused: 3 },
      volumes: { total: 8, inUse: 6, unused: 2 },
    }),
    getDockerProjectsMockHandler([]),
    getSwarmViewMockHandler({ state: "inactive" }),
    getComposeBatchesMockHandler([]),
    feed<StatsFrame>("/api/docker/stats").handler,
  );

  return { calls, follow };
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

/** The card whose header says `title`. */
function card(title: string): HTMLElement {
  const header = screen.getByText(title.toUpperCase());
  const found = header.closest<HTMLElement>("[data-slot=card]")?.parentElement;

  if (!found) {
    throw new Error(`no card says ${title}`);
  }

  return found;
}

/** Says the tab is hidden, or shown, as the browser does. */
function setHidden(isHidden: boolean) {
  Object.defineProperty(document, "hidden", { configurable: true, get: () => isHidden });
  document.dispatchEvent(new Event("visibilitychange"));
}

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  setHidden(false);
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

  it("reads each value once as a dashboard loads, whatever state its stream's two openings tell", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });

    const { calls, follow } = pages();

    await dashboardFollowed(follow);
    await screen.findByText(/Amsterdam/);
    await act(() => vi.advanceTimersByTimeAsync(60_000));

    expect(dashboardReads(calls)).toEqual([1, 1, 1, 1]);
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
    await act(() => new Promise(resolve => setTimeout(resolve, 50)));

    expect([calls("GET /api/docker/apps"), calls("GET /api/docker/overview")]).toEqual([1, 1]);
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

  it("reads again what each change makes stale, and nothing else", async () => {
    const { calls, follow } = pages();

    await dashboardFollowed(follow);
    await screen.findByText("Your VPN is connected!");
    expect(dashboardReads(calls)).toEqual([1, 1, 1, 1]);

    await tell(follow, { kind: "card", service: "gluetun", widget: "gluetun-vpn-status-1", failing: false });
    await waitFor(() => expect(dashboardReads(calls)).toEqual([2, 1, 1, 1]));

    await tell(follow, { kind: "overview", failing: false });
    await waitFor(() => expect(dashboardReads(calls)).toEqual([2, 1, 2, 1]));

    await tell(follow, { kind: "containers", failing: false });
    await waitFor(() => expect(dashboardReads(calls)).toEqual([2, 1, 2, 2]));

    // The dashboard shows no batch and no swarm.
    await tell(follow, { kind: "batches", failing: false }, { kind: "swarm", failing: false });
    await act(() => new Promise(resolve => setTimeout(resolve, 50)));
    expect(dashboardReads(calls)).toEqual([2, 1, 2, 2]);
  });

  it("ends on the server's last value when a change comes while a read of it runs", async () => {
    let city = "Amsterdam";
    let isHeld = false;
    let release = () => {};
    const { calls, follow } = pages();
    const gluetun = { kind: "card", service: "gluetun", widget: "gluetun-vpn-status-1", failing: false } as const;

    network.use(
      getServicesGluetunMockHandler(async () => {
        const answer = exitIn(city);

        if (isHeld) {
          await new Promise<void>(resolve => {
            release = resolve;
          });
        }

        return answer;
      }),
    );

    await dashboardFollowed(follow);
    await screen.findByText(/Amsterdam/);

    // A read that starts before the card changes, and answers after it.
    isHeld = true;
    await tell(follow, gluetun);
    await waitFor(() => expect(calls("GET /api/services/gluetun/gluetun-vpn-status-1")).toBe(2));

    isHeld = false;
    city = "Utrecht";
    await tell(follow, gluetun);

    expect(await screen.findByText(/Utrecht/)).toBeDefined();
    act(() => release());
    await act(() => new Promise(resolve => setTimeout(resolve, 50)));

    expect(screen.getByText(/Utrecht/)).toBeDefined();
    expect(calls("GET /api/services/gluetun/gluetun-vpn-status-1")).toBe(3);
  });

  it("ends on the server's last value when a change comes during a card's first read", async () => {
    let city = "Amsterdam";
    const gluetun = heldAnswer(() => exitIn(city));
    const { calls, follow } = pages();

    gluetun.held.isHeld = true;
    network.use(getServicesGluetunMockHandler(gluetun.resolver));
    renderAt("/");
    await followed(follow, 2);
    await waitFor(() => expect(calls("GET /api/services/gluetun/gluetun-vpn-status-1")).toBe(1));

    // The card changes while its first read, which has no data yet, runs: TanStack does not cancel that one.
    city = "Utrecht";
    gluetun.held.isHeld = false;
    await tell(follow, { kind: "card", service: "gluetun", widget: "gluetun-vpn-status-1", failing: false });
    act(() => gluetun.held.release());

    expect(await screen.findByText(/Utrecht/)).toBeDefined();
    expect(calls("GET /api/services/gluetun/gluetun-vpn-status-1")).toBe(2);
  });

  it("reads the swarm again as /cluster opens when the containers changed during its prefetch, as its link was hovered", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });

    const swarm = heldAnswer(() => ({ state: "inactive" }) as const);
    const { calls, follow } = pages();

    network.use(getSwarmViewMockHandler(swarm.resolver));

    // The swarm read once on /cluster, then left for more than 15 seconds: a hover reads it again, ahead.
    const router = renderAt("/cluster");

    await followed(follow, 2);
    await act(() => router.navigate({ to: "/apps" }));
    await followed(follow, 3);
    await act(() => vi.advanceTimersByTimeAsync(16_000));
    expect(calls("GET /api/docker/swarm")).toBe(1);

    const link = (await screen.findAllByRole("link", { name: "Cluster" }))[0]!;

    swarm.held.isHeld = true;
    fireEvent.mouseEnter(link);
    await waitFor(() => expect(calls("GET /api/docker/swarm")).toBe(2));

    // The prefetch, which no page observes, runs as the containers change, the swarm with them.
    swarm.held.isHeld = false;
    await tell(follow, { kind: "containers", failing: false });
    act(() => swarm.held.release());
    await act(() => vi.advanceTimersByTimeAsync(50));

    fireEvent.click(link);

    await waitFor(() => expect(calls("GET /api/docker/swarm")).toBe(3));
  });

  it("marks a card whose reloads fail and reads nothing, then reads it again with no mark once one succeeds", async () => {
    const { calls, follow } = pages();
    const gluetun = { kind: "card", service: "gluetun", widget: "gluetun-vpn-status-1" } as const;

    await dashboardFollowed(follow);
    await screen.findByText("Your VPN is connected!");

    await tell(follow, { ...gluetun, failing: true });

    expect(await within(card("Gluetun")).findByRole("status")).toHaveProperty("textContent", "Disconnected");
    expect(within(card("Frigate")).queryByRole("status")).toBeNull();
    // Its last value stays beside the mark.
    expect(screen.getByText("Your VPN is connected!")).toBeDefined();
    expect(dashboardReads(calls)).toEqual([1, 1, 1, 1]);

    await tell(follow, { ...gluetun, failing: false });

    await waitFor(() => expect(within(card("Gluetun")).queryByRole("status")).toBeNull());
    await waitFor(() => expect(dashboardReads(calls)).toEqual([2, 1, 1, 1]));
  });

  it("marks the Docker card while the server's reloads of its host or its apps fail", async () => {
    const { follow } = pages();

    await dashboardFollowed(follow);
    await screen.findByText("Docker 29.0.1");

    await tell(follow, { kind: "images", failing: true });
    expect(await within(card("Local")).findByRole("status")).toHaveProperty("textContent", "Disconnected");

    await tell(follow, { kind: "images", failing: false });
    await waitFor(() => expect(within(card("Local")).queryByRole("status")).toBeNull());
  });

  it("closes the stream while the tab is hidden, and opens it again once shown", async () => {
    const { follow } = pages();

    await dashboardFollowed(follow);

    act(() => setHidden(true));
    await waitFor(() => expect(follow.open()).toBe(0));

    act(() => setHidden(false));
    await waitFor(() => expect(follow.open()).toBe(1));
    expect(follow.bodies).toEqual([nothingOfItsOwn, ...Array(2).fill({ cards: followedCards, swarm: false })]);
  });

  it("reads again what the page shows as the stream opens once the tab is shown again, as for a loss", async () => {
    const { calls, follow } = pages();

    await dashboardFollowed(follow);
    await screen.findByText("Your VPN is connected!");
    await waitFor(() => expect(dashboardReads(calls)).toEqual([1, 1, 1, 1]));

    act(() => setHidden(true));
    await waitFor(() => expect(follow.open()).toBe(0));
    act(() => setHidden(false));

    // What changed while it was hidden is in no change it tells: its state reads each value again.
    await waitFor(() => expect(dashboardReads(calls)).toEqual([2, 2, 2, 2]));
  });

  it("connects again a second after the stream was lost, and reads again what the page shows by the state it tells", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });

    const { calls, follow } = pages();

    await dashboardFollowed(follow);
    await screen.findByText("Your VPN is connected!");

    act(() => follow.end());
    await waitFor(() => expect(follow.open()).toBe(0));
    await act(() => vi.advanceTimersByTimeAsync(1_000));
    await waitFor(() => expect(follow.open()).toBe(1));
    expect(follow.bodies).toHaveLength(3);

    // What changed while it was lost is in no change it tells: its state reads each value again.
    await waitFor(() => expect(dashboardReads(calls)).toEqual([2, 2, 2, 2]));
  });

  it("reads again by the next opening's state what an opening after a loss closed on before it told it", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });

    let isQuiet = false;
    const follow = postedFeed<Change>("/api/follow", body => (isQuiet ? [] : followedState(body)));
    const { calls } = pages(placements, follow);
    const router = await dashboardFollowed(follow);

    await screen.findByText("Your VPN is connected!");
    await waitFor(() => expect(dashboardReads(calls)).toEqual([1, 1, 1, 1]));

    // Lost, then opened again, but closed for /apps before it told any state.
    isQuiet = true;
    act(() => follow.end());
    await act(() => vi.advanceTimersByTimeAsync(1_000));
    await followed(follow, 3);
    isQuiet = false;
    await act(() => router.navigate({ to: "/apps" }));
    await followed(follow, 4);

    // The apps, read once by the dashboard, are read again by the state the fourth opening tells.
    await waitFor(() => expect(calls("GET /api/docker/apps")).toBe(2));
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
});
