import { createBrowserHistory, createMemoryHistory, RouterProvider, type RouterHistory } from "@tanstack/react-router";
import { act, render, waitFor } from "@testing-library/react";
import { expect, onTestFinished, vi } from "vitest";
import type { Change } from "#libs/api";
import { AppProviders } from "#app-providers.tsx";
import type { FollowFeed } from "#mock/network.ts";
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
