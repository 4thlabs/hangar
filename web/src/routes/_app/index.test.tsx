import { act, cleanup, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  getDockerOverviewQueryKey,
  getDockerProjectsQueryKey,
  getServicesGluetunQueryKey,
  getWidgetsPlacementsQueryKey,
  type DockerOverview,
  type FinnhubData,
  type FrigateData,
  type GluetunData,
  type JellyfinItem,
  type ProjectSummary,
  type WidgetPlacement,
} from "#libs/api";
import {
  getConfigReadMockHandler,
  getDockerOverviewMockHandler,
  getDockerProjectsMockHandler,
  getEnvReadMockHandler,
  getJobsListMockHandler,
  getSelfUpdateStatusMockHandler,
  getServicesBackrestMockHandler,
  getServicesBeszelMockHandler,
  getServicesFinnhubMockHandler,
  getServicesForgejoMockHandler,
  getServicesFrigateMockHandler,
  getServicesGithubMockHandler,
  getServicesGluetunMockHandler,
  getServicesJellyfinMockHandler,
  getServicesMinifluxMockHandler,
  getServicesTcgCollectorMockHandler,
  getStoreStatusMockHandler,
  getWidgetsPlacementsMockHandler,
} from "#libs/api/mock";
import { coded, countCalls, followFeed, network, versioned } from "#mock/network.ts";
import { followed, heldRead, leavingFor, renderAt, tell } from "#mock/page.tsx";

const placements: WidgetPlacement[] = [
  { key: "clock-1", type: "clock", column: 1, link: null },
  { key: "docker-general-stats-1", type: "docker-general-stats", column: 1, link: null },
  { key: "gluetun-vpn-status-1", type: "gluetun-vpn-status", column: 2, link: "https://gluetun.example.com" },
  { key: "frigate-events-1", type: "frigate-events", column: 3, link: "https://frigate.example.com" },
  { key: "miniflux-entries-1", type: "miniflux-entries", column: 3, link: "https://miniflux.example.com" },
];

const gluetun: GluetunData = {
  publicIp: { publicIp: "203.0.113.7", city: "Amsterdam", country: "Netherlands" },
};

const frigate: FrigateData = {
  stats: { cameraCount: 2, detectionFps: 4.25, detectors: [{ name: "coral", inferenceSpeed: 8.5 }] },
  events: [
    {
      id: "1700000000.5-abc",
      thumbnailId: "thumbnail.1700000000.5-abc",
      camera: "frigate_front_door",
      label: "person",
      subLabel: "Ana",
      startTime: "2023-11-14T22:13:20.500Z",
    },
  ],
};

const overview: DockerOverview = {
  version: "29.0.1",
  memory: 16_000_000_000,
  containers: { total: 12, running: 10, stopped: 2 },
  images: { total: 20, unused: 3 },
  volumes: { total: 8, inUse: 6, unused: 2 },
};

/**
 * Finnhub's parts: Apple's, or, when `isBroken`, quotes that are no list, which the contract refuses and the card cannot
 * render.
 */
function stocks({ isBroken }: { isBroken: boolean }): FinnhubData {
  if (isBroken) {
    // Cast: the contract refuses this body, which a server newer or older than the page may send, and the card must
    // fail on it alone.
    return { quotes: {}, profiles: [], closes: [] } as unknown as FinnhubData;
  }

  return {
    quotes: [{ symbol: "AAPL", price: 190.5, changePercent: 1.06, high: 191, low: 187, open: 188 }],
    profiles: [{ symbol: "AAPL", name: "Apple Inc", currency: "USD" }],
    closes: [{ symbol: "AAPL", closes: [] }],
  };
}

/** gluetun's answer: where it exits, or, when `isGluetunDown`, its service failing. */
function gluetunAnswer(isGluetunDown: boolean): GluetunData {
  if (isGluetunDown) {
    throw coded(502, {
      code: "widgets.unavailable",
      params: { widget: "gluetun-vpn-status" },
      message: "the gluetun-vpn-status widget could not be loaded.",
    });
  }

  return gluetun;
}

/** Miniflux's answer: its service failing. */
function minifluxDown(): never {
  throw coded(502, {
    code: "widgets.unavailable",
    params: { widget: "miniflux-entries" },
    message: "the miniflux-entries widget could not be loaded. See the server's log.",
  });
}

/** What the dashboard of `shown` calls: its widgets' data, and Docker's host and its apps, none installed. */
function dashboard({
  shown = placements,
  isGluetunDown = () => false,
  apps = [],
}: { shown?: WidgetPlacement[]; isGluetunDown?: () => boolean; apps?: ProjectSummary[] } = {}) {
  network.use(
    getWidgetsPlacementsMockHandler(shown),
    getServicesGluetunMockHandler(() => versioned(gluetunAnswer(isGluetunDown()))),
    getServicesFrigateMockHandler(versioned(frigate)),
    getServicesMinifluxMockHandler(minifluxDown),
    getDockerOverviewMockHandler(versioned(overview)),
    getDockerProjectsMockHandler(versioned(apps)),
  );
}

/** The card whose header says `title`, once loaded: its pending card says the same. */
async function card(title: string): Promise<HTMLElement> {
  return await waitFor(() => {
    const loaded = screen
      .getAllByText(title.toUpperCase())
      .map(header => header.closest<HTMLElement>("[data-slot=card]"))
      .find(found => found !== null && !found.hasAttribute("aria-busy"));

    // Thrown, so that `waitFor` tries again until the card is loaded.
    if (!loaded) {
      throw new Error(`no loaded card says ${title}`);
    }

    return loaded;
  });
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe("/", () => {
  it("places each widget in its column, in the order of hangar.yml", async () => {
    dashboard();
    renderAt("/");

    await card("Frigate");

    const columns = screen.getByRole("main").querySelectorAll(":scope > .grid > div");

    const titles = (column: Element | undefined) =>
      [...(column?.querySelectorAll("[data-slot=card-title]") ?? [])].map(title => title.textContent);

    // The clock has no header.
    expect(columns).toHaveLength(3);
    expect(titles(columns[0])).toEqual(["LOCAL"]);
    expect(titles(columns[1])).toEqual(["GLUETUN"]);
    expect(titles(columns[2])).toEqual(["FRIGATE", "MINIFLUX"]);
  });

  it("lays its columns out in a grid inside its main, which the frame makes a flex column", async () => {
    dashboard();
    renderAt("/");

    await card("Frigate");

    // jsdom applies no CSS, so this checks the structure. The frame styles its main as a flex column, by a rule more
    // specific than `grid`: a grid on the main itself would stack the columns in one.
    const main = screen.getByRole("main");

    expect(main.classList.contains("grid")).toBe(false);
    expect(main.querySelector(":scope > .grid")?.querySelectorAll(":scope > div")).toHaveLength(3);
  });

  it("keeps the page it leaves until the placements are read, then shows the columns, each widget's still bar at once", async () => {
    const read = heldRead();

    dashboard();
    network.use(
      getWidgetsPlacementsMockHandler(async () => {
        await read.hold();

        return placements;
      }),
      // Never answered: a widget's own read is no read of the page's.
      getServicesFrigateMockHandler(() => new Promise<FrigateData>(() => {}).then(versioned)),
    );

    const page = await leavingFor("/");

    await read.asked();
    expect(page.isLeftShown()).toBe(true);
    expect(screen.queryByText("FRIGATE")).toBeNull();

    await read.release();

    const titles = await screen.findAllByText("FRIGATE");

    expect(page.isLeftShown()).toBe(false);
    expect(page.pendings()).toEqual([]);
    // Its widget waits for its service in its card, still: no `Pending` of the page's.
    expect(titles.some(title => title.closest("[data-slot=card]")?.getAttribute("aria-busy") === "true")).toBe(true);
  });

  it("shows why the placements could not be read from its loader, in the page rather than the frame's error", async () => {
    network.use(
      getWidgetsPlacementsMockHandler(() => {
        throw coded(400, {
          code: "config.invalid",
          params: { field: "widgets", reason: "a column is out of range" },
          message: "invalid hangar.yml",
        });
      }),
    );

    renderAt("/");

    expect(await screen.findByText("Could not read the dashboard")).toBeDefined();
    expect(screen.queryByText("Could not open this page")).toBeNull();
  });

  it("shows its widgets at once, never faded", async () => {
    dashboard();
    renderAt("/");

    const frigateCard = await card("Frigate");

    // jsdom applies no CSS, so this checks the classes: a widget never fades, nor the columns that hold them.
    expect(screen.getByRole("main").querySelector("[data-slot=fade-in]")).toBeNull();
    expect(frigateCard.querySelector("[class*=animate-in]")).toBeNull();
  });

  it("keeps a widget's frame and title while its service is read, a still bar inside, said to a screen reader alone", async () => {
    dashboard();
    // Never answered.
    network.use(getServicesFrigateMockHandler(() => new Promise<FrigateData>(() => {}).then(versioned)));
    renderAt("/");

    await card("Local");

    const pending = screen
      .getAllByText("FRIGATE")
      .map(title => title.closest<HTMLElement>("[data-slot=card]"))
      .find(found => found?.getAttribute("aria-busy") === "true");

    if (!pending) {
      throw new Error("no pending card says FRIGATE");
    }

    expect(pending.querySelector("[data-slot=card-title]")?.textContent).toBe("FRIGATE");
    // jsdom applies no CSS, so this checks the classes: one bar of the muted colour, still, no spinner, and its words
    // for a screen reader alone.
    expect(Array.from(pending.querySelectorAll("[data-slot=widget-skeleton]"), bar => [...bar.classList])).toEqual([
      expect.arrayContaining(["h-2", "w-full", "rounded-md", "bg-muted"]),
    ]);

    expect(pending.querySelector("[class*=animate-]")).toBeNull();
    expect(pending.querySelector("[data-slot=spinner]")).toBeNull();

    const status = within(pending).getByRole("status");

    expect(status.textContent).toBe("Reading…");
    expect(status.classList.contains("sr-only")).toBe(true);
  });

  it("shows what each widget loaded, its link to its service and its images relayed by the server", async () => {
    dashboard();
    renderAt("/");

    const frigateCard = await card("Frigate");

    expect(within(frigateCard).getByText("2 cameras")).toBeDefined();
    expect(
      within(frigateCard)
        .getByRole("link", { name: /FRIGATE/ })
        .getAttribute("href"),
    ).toBe("https://frigate.example.com");

    expect(within(frigateCard).getByRole("link", { name: "person · Ana" }).getAttribute("href")).toBe(
      "https://frigate.example.com/explore?event_id=1700000000.5-abc",
    );

    expect(frigateCard.querySelector("li img")?.getAttribute("src")).toBe(
      "/api/services/images/frigate-events-1/thumbnail.1700000000.5-abc",
    );

    expect(await screen.findByText("Your VPN is connected!")).toBeDefined();
    expect(screen.getByText("203.0.113.7 - Amsterdam, Netherlands")).toBeDefined();
  });

  it("shows Jellyfin's counts and a poster per show, read from its service with the parts its card shows", async () => {
    const asked: string[] = [];

    const item = (id: string, kind: string, fields: Partial<JellyfinItem>): JellyfinItem => ({
      id,
      kind,
      name: id,
      seriesId: null,
      seriesName: null,
      albumArtist: null,
      productionYear: null,
      imageId: null,
      ...fields,
    });

    network.use(
      getWidgetsPlacementsMockHandler([
        { key: "jellyfin-latest-1", type: "jellyfin-latest", column: 2, link: "https://jellyfin.example.com" },
      ]),
      getServicesJellyfinMockHandler(({ request }) => {
        asked.push(new URL(request.url).search);

        return versioned({
          counts: { movies: 120, series: 30, episodes: 900, songs: 4000 },
          latest: [
            item("e1", "Episode", { seriesId: "s1", seriesName: "A Show", imageId: "poster.s1" }),
            item("e2", "Episode", { seriesId: "s1", seriesName: "A Show", imageId: "poster.s1" }),
            item("m1", "Movie", { name: "A Film", productionYear: 2024, imageId: "poster.m1" }),
          ],
        });
      }),
    );

    renderAt("/");

    const jellyfin = await card("Jellyfin");
    const posters = within(jellyfin).getAllByRole("listitem");

    expect(within(jellyfin).getByText("120 movies")).toBeDefined();
    expect(posters.map(poster => poster.textContent)).toEqual(["A Show", "A Film2024"]);
    expect(posters[0]?.querySelector("img")?.getAttribute("src")).toBe(
      "/api/services/images/jellyfin-latest-1/poster.s1",
    );

    expect(posters[0]?.querySelector("a")?.getAttribute("href")).toBe(
      "https://jellyfin.example.com/web/#/details?id=s1",
    );

    expect(asked).toEqual(["?counts=true&latest=100"]);
  });

  it("shows each other card from the parts its read asks of its service", async () => {
    const asked: string[] = [];

    const read =
      <T,>(answer: T) =>
      ({ request }: { request: Request }) => {
        const url = new URL(request.url);

        asked.push(`${url.pathname}${url.search}`);

        return versioned(answer);
      };

    network.use(
      getWidgetsPlacementsMockHandler([
        { key: "backrest-summary-1", type: "backrest-summary", column: 1, link: null },
        { key: "beszel-server-stats-1", type: "beszel-server-stats", column: 2, link: null },
        { key: "forgejo-ci-1", type: "forgejo-ci", column: 2, link: null },
        { key: "github-releases-1", type: "github-releases", column: 3, link: null },
        { key: "tcg-collector-cards-1", type: "tcg-collector-cards", column: 3, link: null },
        { key: "frigate-events-1", type: "frigate-events", column: 3, link: null },
        { key: "miniflux-entries-1", type: "miniflux-entries", column: 3, link: null },
      ]),
      getServicesFrigateMockHandler(read(frigate)),
      getServicesMinifluxMockHandler(
        read({
          unread: 3,
          entries: [
            {
              id: 9,
              title: "A new post",
              url: "https://blog.example.com/9",
              feedTitle: "A blog",
              publishedAt: "2026-11-25T08:00:00+01:00",
              isUnread: true,
            },
          ],
        }),
      ),
      getServicesBackrestMockHandler(
        read({
          repositories: [
            {
              id: "nas",
              status: "SUCCESS",
              health: "healthy" as const,
              lastRunAt: null,
              successes: 1,
              bytesAdded: 1536,
              protectedBytes: 734_003_200,
              nextBackupAt: null,
            },
          ],
        }),
      ),
      getServicesBeszelMockHandler(
        read({
          systems: [
            {
              id: "a1",
              name: "the-nas",
              status: "up",
              up: true,
              uptime: null,
              cpu: 1,
              memory: 1,
              disk: 1,
              temperature: null,
              cpuModel: null,
            },
          ],
        }),
      ),
      getServicesForgejoMockHandler(
        read({
          repositories: [
            {
              fullName: "ana/hangar",
              url: "https://f.example.com/ana/hangar",
              updatedAt: "2026-11-25T09:00:00Z",
              archived: false,
            },
          ],
          runs: [
            {
              id: 1,
              repository: "ana/hangar",
              title: "Run 1",
              status: "running",
              reference: "main",
              url: "https://f.example.com/ana/hangar/actions/runs/1",
              createdAt: "2026-11-26T08:00:00Z",
              startedAt: null,
            },
          ],
        }),
      ),
      getServicesGithubMockHandler(
        read({
          releases: [
            {
              repository: "glanceapp/glance",
              tag: "v0.9.0",
              url: "https://github.com/glanceapp/glance/releases/tag/v0.9.0",
              publishedAt: "2026-11-25T10:00:00Z",
            },
          ],
        }),
      ),
      getServicesTcgCollectorMockHandler(
        read({
          cards: [
            {
              game: 21,
              product: 7,
              imageId: "card.21-7",
              card: { name: "Luke Skywalker", expansion: null, version: null, trend: 12.5, low: 9.9, trendFoil: null },
            },
          ],
          prices: { days: 14, cards: [{ game: 21, product: 7, history: [] }] },
        }),
      ),
    );

    renderAt("/");

    const backrest = await card("Backrest");

    expect(within(backrest).getByText("nas")).toBeDefined();
    // Binary units, as /apps and /cluster write them: the card's total and the repository's own.
    expect(within(backrest).getAllByText("700 MiB protected")).toHaveLength(2);
    expect(within(backrest).getByText("1.5 KiB added")).toBeDefined();
    expect(within(await card("Beszel")).getByText("the-nas")).toBeDefined();
    expect(within(await card("Forgejo")).getAllByText("ana/hangar")).toHaveLength(2);
    expect(within(await card("Releases")).getByText("glanceapp/glance")).toBeDefined();

    const tcg = await card("TCG Collector");

    expect(within(tcg).getByText("Luke Skywalker")).toBeDefined();
    expect(tcg.querySelector("li img")?.getAttribute("src")).toBe(
      "/api/services/images/tcg-collector-cards-1/card.21-7",
    );

    const miniflux = await card("Miniflux");

    expect(within(miniflux).getByText("A new post")).toBeDefined();
    expect(within(miniflux).getByText("3 unread")).toBeDefined();
    expect(within(await card("Frigate")).getByText("2 cameras")).toBeDefined();
    // The limits are the cards' own: five events, eight entries.
    expect(asked.toSorted()).toEqual([
      "/api/services/backrest/backrest-summary-1?repositories=true",
      "/api/services/beszel/beszel-server-stats-1?systems=true",
      "/api/services/forgejo/forgejo-ci-1?repositories=true&runs=true",
      "/api/services/frigate/frigate-events-1?stats=true&events=5",
      "/api/services/github/github-releases-1?releases=true",
      "/api/services/miniflux/miniflux-entries-1?unread=true&entries=8",
      "/api/services/tcg-collector/tcg-collector-cards-1?cards=true&prices=true",
    ]);
  });

  it("shows Docker's host from the Docker routes", async () => {
    dashboard();
    renderAt("/");

    const docker = await card("Local");

    expect(await within(docker).findByText("Docker 29.0.1")).toBeDefined();
    // The images' count alone: their size would take the daemon's disk usage, which walks every volume.
    expect(within(docker).getByText("3 unused")).toBeDefined();
    expect(within(docker).queryByText(/GiB|MiB|KiB/)).toBeNull();
  });

  it("lists the installed apps the image check found an update for, each linked to its page", async () => {
    const app = (name: string, updateAvailable: boolean): ProjectSummary => ({
      name,
      icon: null,
      category: null,
      status: "running",
      serviceCount: 1,
      runningCount: 1,
      unhealthyCount: 0,
      containerIds: [`${name}-1`],
      updateAvailable,
    });

    dashboard({
      shown: placements.filter(placement => placement.type === "docker-general-stats"),
      apps: [app("miniflux", true), app("frigate", false), app("jellyfin", true)],
    });

    renderAt("/");

    const docker = await card("Local");
    const links = await within(docker).findAllByRole("link");

    expect(within(docker).getByText("Updates available")).toBeDefined();
    expect(links.map(link => [link.textContent, link.getAttribute("href")])).toEqual([
      ["jellyfin", "/apps/jellyfin"],
      ["miniflux", "/apps/miniflux"],
    ]);
  });

  it("shows a widget whose service failed as unavailable, at once, beside the others", async () => {
    const calls = countCalls();

    dashboard();
    renderAt("/");

    expect(await screen.findByText("Miniflux is unavailable")).toBeDefined();
    expect(screen.getByText("Its service did not answer. See the server's log.")).toBeDefined();
    expect(calls("GET /api/services/miniflux/miniflux-entries-1")).toBe(1);
    expect(screen.getByText("Your VPN is connected!")).toBeDefined();
  });

  it("shows a card that cannot render what its service answered as unavailable, beside the others", async () => {
    network.use(
      getWidgetsPlacementsMockHandler([
        { key: "gluetun-vpn-status-1", type: "gluetun-vpn-status", column: 2, link: null },
        { key: "stock-prices-1", type: "stock-prices", column: 3, link: null },
      ]),
      // A body with no stocks, which the contract refuses: the card cannot render it.
      getServicesGluetunMockHandler(versioned(gluetun)),
      getServicesFinnhubMockHandler(versioned(stocks({ isBroken: true }))),
    );

    vi.spyOn(console, "error").mockImplementation(() => undefined);
    renderAt("/");

    expect(await screen.findByText("Stocks is unavailable")).toBeDefined();
    expect(screen.getByText("The card could not show what its service answered.")).toBeDefined();
    expect(await screen.findByText("Your VPN is connected!")).toBeDefined();
  });

  it("shows a card that threw once again, when its data is read again and renders", async () => {
    let isBroken = true;
    const follow = followFeed();

    network.use(
      getWidgetsPlacementsMockHandler([{ key: "stock-prices-1", type: "stock-prices", column: 3, link: null }]),
      getServicesFinnhubMockHandler(() => versioned(stocks({ isBroken }))),
      follow.handler,
    );

    vi.spyOn(console, "error").mockImplementation(() => undefined);
    renderAt("/");

    expect(await screen.findByText("Stocks is unavailable")).toBeDefined();

    // Opened again as the card mounts, then told its new value.
    await followed(follow, 2);
    isBroken = false;
    await tell(follow, {
      kind: "card",
      service: "finnhub",
      widget: "stock-prices-1",
      read: { quotes: true, profiles: true, closes: true },
      failing: false,
      version: "v2",
    });

    expect(await screen.findByText("$190.50")).toBeDefined();
    expect(screen.queryByText("Stocks is unavailable")).toBeNull();
  });

  it("keeps a card's data when reading it again fails", async () => {
    let isGluetunDown = false;
    const calls = countCalls();
    const follow = followFeed();

    dashboard({ isGluetunDown: () => isGluetunDown });
    network.use(follow.handler);

    const router = renderAt("/");
    const { queryClient } = router.options.context;

    await screen.findByText("Your VPN is connected!");

    // Told a new value, which the service fails to give as the card reads it.
    await followed(follow, 2);
    isGluetunDown = true;
    await tell(follow, {
      kind: "card",
      service: "gluetun",
      widget: "gluetun-vpn-status-1",
      read: { publicIp: true },
      failing: false,
      version: "v2",
    });

    await waitFor(() => expect(calls("GET /api/services/gluetun/gluetun-vpn-status-1")).toBe(2));
    await waitFor(() =>
      expect(
        queryClient.getQueryState(getServicesGluetunQueryKey("gluetun-vpn-status-1", { publicIp: true }))?.status,
      ).toBe("error"),
    );

    expect(screen.getByText("Your VPN is connected!")).toBeDefined();
    expect(screen.queryByText("Gluetun is unavailable")).toBeNull();
  });

  it("reads the Docker card's host and its apps again each as the follow stream says it changed, and not before", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });

    const calls = countCalls();
    const follow = followFeed();
    const docker = () => [calls("GET /api/docker/overview"), calls("GET /api/docker/apps")];

    dashboard();
    network.use(follow.handler);
    renderAt("/");
    await card("Local");
    // Opened again as the cards mount: the state each opening tells reads nothing again.
    await followed(follow, 2);
    await act(() => vi.advanceTimersByTimeAsync(60_000));
    expect(docker()).toEqual([1, 1]);

    await tell(follow, { kind: "overview", failing: false, version: "v2" });
    await waitFor(() => expect(docker()).toEqual([2, 1]));

    await tell(follow, { kind: "images", failing: false, version: "v2" });
    await waitFor(() => expect(docker()).toEqual([2, 2]));
  });

  it("shows the Docker card again as the follow stream says the daemon is back, after it failed", async () => {
    let isDaemonDown = true;
    const calls = countCalls();
    const follow = followFeed();

    network.use(
      follow.handler,
      getWidgetsPlacementsMockHandler(placements.filter(placement => placement.type === "docker-general-stats")),
      // A refusal that is not tried again, so that the test waits for no retry.
      getDockerOverviewMockHandler(() => {
        if (isDaemonDown) {
          throw coded(409, { code: "docker.unavailable", message: "the Docker daemon is not reachable." });
        }

        return versioned(overview);
      }),
      getDockerProjectsMockHandler(versioned([])),
    );

    renderAt("/");

    expect(await screen.findByText("Local is unavailable")).toBeDefined();
    await followed(follow, 1);
    // The card's read, then once more as the stream opened: it tells a version of the overview, which a read that
    // failed holds none of. The page comes whole, so its card has read and failed by then.
    await waitFor(() => expect(calls("GET /api/docker/overview")).toBe(2));

    isDaemonDown = false;
    await tell(follow, { kind: "overview", failing: false, version: "v2" });

    expect(await screen.findByText("Docker 29.0.1")).toBeDefined();
    expect(calls("GET /api/docker/overview")).toBe(3);
  });

  it("reads the installed apps of the Docker card along with its host, not after it", async () => {
    const calls = countCalls();

    network.use(
      getWidgetsPlacementsMockHandler(placements.filter(placement => placement.type === "docker-general-stats")),
      // Never answered.
      getDockerOverviewMockHandler(() => new Promise<DockerOverview>(() => {}).then(versioned)),
      getDockerProjectsMockHandler(versioned([])),
    );

    renderAt("/");

    await waitFor(() => expect(calls("GET /api/docker/overview")).toBe(1));
    await waitFor(() => expect(calls("GET /api/docker/apps")).toBe(1));
  });

  it("reads a widget that failed again when the dashboard is opened again", async () => {
    const calls = countCalls();

    dashboard();
    // What `/settings` reads, on the way.
    network.use(
      getStoreStatusMockHandler({ url: "u", installed: false, sync: null }),
      getEnvReadMockHandler({ variables: {} }),
      getConfigReadMockHandler({ source: "" }),
      getJobsListMockHandler([]),
      getSelfUpdateStatusMockHandler({ state: "unavailable", reason: "no_container", run: null }),
    );

    const router = renderAt("/");

    expect(await screen.findByText("Miniflux is unavailable")).toBeDefined();
    expect(calls("GET /api/services/miniflux/miniflux-entries-1")).toBe(1);

    await act(() => router.navigate({ to: "/settings" }));
    await act(() => router.navigate({ to: "/" }));

    expect(await screen.findByText("Miniflux is unavailable")).toBeDefined();
    await waitFor(() => expect(calls("GET /api/services/miniflux/miniflux-entries-1")).toBe(2));
  });

  it("shows its cards' data at once when opened again past Query's 5 minutes, its reads kept meanwhile", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    dashboard({ shown: placements.filter(placement => placement.type !== "miniflux-entries") });

    const router = renderAt("/");
    const { queryClient } = router.options.context;

    const kept = () =>
      [
        getWidgetsPlacementsQueryKey(),
        getServicesGluetunQueryKey("gluetun-vpn-status-1", { publicIp: true }),
        getDockerOverviewQueryKey(),
        getDockerProjectsQueryKey(),
      ].map(queryKey => queryClient.getQueryData(queryKey) !== undefined);

    await card("Frigate");
    await card("Local");
    await screen.findByText("Your VPN is connected!");

    await act(() => router.navigate({ to: "/$", params: { _splat: "nowhere" } }));
    // Past Query's default `gcTime`, 5 minutes, with no card showing them.
    await act(() => vi.advanceTimersByTimeAsync(6 * 60_000));

    expect(kept()).toEqual([true, true, true, true]);

    await act(() => router.navigate({ to: "/" }));

    const main = screen.getByRole("main");

    expect(main.hasAttribute("aria-busy")).toBe(false);
    expect(main.querySelectorAll("[aria-busy]")).toHaveLength(0);
    expect(within(main).getByText("Your VPN is connected!")).toBeDefined();
    expect(within(main).getByText("Docker 29.0.1")).toBeDefined();
  });

  it("reads no Docker route without a Docker card", async () => {
    const calls = countCalls();

    dashboard({
      shown: placements.filter(placement => placement.type !== "docker-general-stats"),
    });

    renderAt("/");

    await card("Frigate");

    expect(calls("GET /api/docker/overview")).toBe(0);
  });
});
