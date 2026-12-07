import { createBrowserHistory, createMemoryHistory, RouterProvider, type RouterHistory } from "@tanstack/react-router";
import { act, render, screen, waitFor } from "@testing-library/react";
import { expect, onTestFinished, vi } from "vitest";
import type { Change } from "#libs/api";
import { AppProviders } from "#app-providers.tsx";
import type { FollowFeed } from "#mock/network.ts";
import { pendingsAdded } from "#mock/pendings-added.ts";
import { createPage } from "#page.ts";

/** An `EventSource` the test drives: each one the page opens is kept, which the test opens and sends items on. */
export class FakeEventSource {
  static readonly CONNECTING = 0;
  static readonly OPEN = 1;
  static readonly CLOSED = 2;

  /** Every source opened since `stubEventSource`. */
  static sources: FakeEventSource[] = [];

  readonly url: string;
  readyState = FakeEventSource.CONNECTING;
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: string }) => void) | null = null;
  onerror: (() => void) | null = null;

  constructor(url: string) {
    this.url = url;
    FakeEventSource.sources.push(this);
  }

  /** The last source of `url` the page holds open. */
  static of(url: string): FakeEventSource | undefined {
    return FakeEventSource.sources.findLast(
      source => source.url === url && source.readyState !== FakeEventSource.CLOSED,
    );
  }

  addEventListener() {}

  close() {
    this.readyState = FakeEventSource.CLOSED;
  }

  /** The server answered: the stream is open. */
  open() {
    this.readyState = FakeEventSource.OPEN;
    this.onopen?.();
  }

  /** An item of the stream. */
  send(item: unknown) {
    this.onmessage?.({ data: JSON.stringify(item) });
  }

  /** The stream is lost for good, as when the server answers a 502 while it restarts. */
  fail() {
    this.readyState = FakeEventSource.CLOSED;
    this.onerror?.();
  }
}

/**
 * Puts `FakeEventSource` in place of `EventSource`, its sources forgotten, for a test that drives a lost stream and its
 * reconnection, which msw's `sse()` does not: the rest is answered by the network. `vi.unstubAllGlobals()` undoes it.
 */
export function stubEventSource() {
  FakeEventSource.sources = [];
  vi.stubGlobal("EventSource", FakeEventSource);
}

/**
 * Waits until the page opened its follow stream `opens` times: a page whose body changes, as the dashboard's as its
 * cards mount or `/cluster`'s as it shows the swarm, opens it again, and a change told before would go to the stream it
 * closes. What the test tells after goes to the last one, after the state it opened with. A stream the page closed as
 * its answer came may still count as open: msw tells its handler nothing of it.
 */
export async function followed(follow: FollowFeed, opens: number) {
  await waitFor(() => expect(follow.bodies).toHaveLength(opens));
}

/**
 * Tells `changes` on the last follow stream the page opened, once it opened one, as the server does as values change.
 */
export async function tell(follow: FollowFeed, ...changes: Change[]) {
  await waitFor(() => expect(follow.open()).toBeGreaterThan(0));
  act(() => {
    for (const change of changes) {
      follow.send(change);
    }
  });
}

/** A read the test holds: its handler waits in `hold` until the test lets it go. */
export function heldRead() {
  let release: () => void = () => {};
  const released = new Promise<void>(resolve => (release = resolve));
  let asked = 0;

  return {
    /** Waits, in the handler, until the test lets the read go. */
    hold: async () => {
      asked += 1;
      await released;
    },
    /** Resolves once the page asked for the read. */
    asked: () => waitFor(() => expect(asked).toBeGreaterThan(0)),
    /** Lets the reads held go, and the page render what they bring. */
    release: async () => {
      await act(async () => release());
    },
  };
}

/**
 * The frame's not-found page, which reads nothing of its own, left for `path` as a link does: the router loads `path`
 * meanwhile, through the reads its loader awaits, which the test's handlers may hold.
 */
export async function leavingFor(path: string) {
  const router = renderAt("/left-behind");

  await screen.findByRole("heading", { name: "Page not found" });

  const observer = new MutationObserver(() => {});

  observer.observe(document.body, { childList: true, subtree: true });
  onTestFinished(() => observer.disconnect());
  act(() => router.history.push(path));

  return {
    router,
    /** Whether the page left is still on screen. */
    isLeftShown: () => screen.queryByRole("heading", { name: "Page not found" }) !== null,
    /** The `Pending` places, the router's pending page's among them, committed since the navigation started. */
    pendings: () => pendingsAdded(observer),
  };
}

/** The page at `path`, with the preferences the cookies hold. */
export function renderAt(path: string) {
  return renderIn(createMemoryHistory({ initialEntries: [path] }));
}

/**
 * The page's router at `path`, which no component renders: only its loaders can read. The reads they started are
 * cancelled and forgotten once the test ends, so that none is answered under the next one.
 */
export function unrenderedAt(path: string) {
  const page = createPage({ history: createMemoryHistory({ initialEntries: [path] }) });

  onTestFinished(async () => {
    await page.queryClient.cancelQueries();
    page.queryClient.clear();
  });

  return page;
}

/**
 * The page at `path` in the window's own history, for what only a browser's history does, as asking before a reload.
 * The window's history is put back once the test ends.
 */
export function renderInBrowserAt(path: string) {
  window.history.replaceState(null, "", path);

  const history = createBrowserHistory();

  onTestFinished(() => {
    history.destroy();
    window.history.replaceState(null, "", "/");
  });

  return renderIn(history);
}

/** The page at the location of `history`, with the preferences the cookies hold. */
function renderIn(history: RouterHistory) {
  const { queryClient, router, preferences } = createPage({ history });

  render(
    <AppProviders queryClient={queryClient} preferences={preferences}>
      <RouterProvider router={router} />
    </AppProviders>,
  );

  return router;
}
