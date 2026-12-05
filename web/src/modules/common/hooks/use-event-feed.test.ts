import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { http } from "msw";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { network, postedFeed } from "#mock/network.ts";
import { FakeEventSource, stubEventSource } from "#mock/page.tsx";
import { useEventFeed } from "#modules/common/hooks/use-event-feed.ts";

/** The sources opened on `url`, open or closed. */
function sourcesOf(url: string): FakeEventSource[] {
  return FakeEventSource.sources.filter(source => source.url === url);
}

/** Says the tab is hidden, or shown, as the browser does. */
function setHidden(isHidden: boolean) {
  Object.defineProperty(document, "hidden", { configurable: true, get: () => isHidden });
  document.dispatchEvent(new Event("visibilitychange"));
}

// The feed's own tests drive its connection, its loss and its reconnection: the fake `EventSource` (ADR 0002,
// decision 13).
beforeEach(() => {
  stubEventSource();
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.useRealTimers();
  setHidden(false);
});

describe("useEventFeed", () => {
  it("hands each item to the latest handler, and connects once whatever the renders", () => {
    const seen: string[] = [];

    const { rerender } = renderHook(
      ({ tag }) => useEventFeed<number>("/feed", { onItem: item => seen.push(`${tag}${item}`) }),
      {
        initialProps: { tag: "a" },
      },
    );

    act(() => FakeEventSource.of("/feed")?.open());
    act(() => FakeEventSource.of("/feed")?.send(1));
    rerender({ tag: "b" });
    act(() => FakeEventSource.of("/feed")?.send(2));

    expect(seen).toEqual(["a1", "b2"]);
    expect(sourcesOf("/feed")).toHaveLength(1);
  });

  it("says the feed is down once lost, connects again after a wait doubled by each failure, and up once open", () => {
    vi.useFakeTimers();

    const downs = vi.fn();
    const opens = vi.fn();
    const { result } = renderHook(() => useEventFeed("/feed", { onItem: () => {}, onDown: downs, onOpen: opens }));

    act(() => sourcesOf("/feed")[0]?.fail());

    expect(result.current.isDown).toBe(true);
    expect(downs).toHaveBeenCalledTimes(1);

    act(() => {
      vi.advanceTimersByTime(999);
    });

    expect(sourcesOf("/feed")).toHaveLength(1);
    act(() => {
      vi.advanceTimersByTime(1);
    });

    expect(sourcesOf("/feed")).toHaveLength(2);

    // Failed again before it opened: the next wait is twice as long.
    act(() => sourcesOf("/feed")[1]?.fail());
    act(() => {
      vi.advanceTimersByTime(1_999);
    });

    expect(sourcesOf("/feed")).toHaveLength(2);
    act(() => {
      vi.advanceTimersByTime(1);
    });

    expect(sourcesOf("/feed")).toHaveLength(3);

    act(() => sourcesOf("/feed")[2]?.open());

    expect(result.current.isDown).toBe(false);
    expect(opens).toHaveBeenCalledTimes(1);
  });

  it("closes the feed while the tab is hidden, and opens it again once shown", () => {
    const closes = vi.fn();

    renderHook(() => useEventFeed("/feed", { onItem: () => {}, onClose: closes }));

    act(() => setHidden(true));

    expect(sourcesOf("/feed")[0]?.readyState).toBe(FakeEventSource.CLOSED);
    expect(closes).toHaveBeenCalledTimes(1);

    act(() => setHidden(false));

    expect(sourcesOf("/feed")).toHaveLength(2);
    expect(FakeEventSource.of("/feed")).toBe(sourcesOf("/feed")[1]);
  });

  it("opens no feed for a null url, and one once it is given", () => {
    const { rerender } = renderHook(({ url }) => useEventFeed(url, { onItem: () => {} }), {
      initialProps: { url: null as string | null },
    });

    expect(FakeEventSource.sources).toHaveLength(0);

    rerender({ url: "/feed?since=3" });

    expect(sourcesOf("/feed?since=3")).toHaveLength(1);
  });

  it("posts its body, as JSON, and connects again as the body changes, not as it renders the same", async () => {
    const posted = postedFeed<number>("/posted");
    const seen: number[] = [];

    network.use(posted.handler);

    const { rerender } = renderHook(
      ({ body }) => useEventFeed<number>("/posted", { onItem: item => seen.push(item) }, body),
      { initialProps: { body: JSON.stringify({ cards: ["a"] }) } },
    );

    await waitFor(() => expect(posted.open()).toBe(1));
    act(() => posted.send(1));
    await waitFor(() => expect(seen).toEqual([1]));

    rerender({ body: JSON.stringify({ cards: ["a"] }) });
    rerender({ body: JSON.stringify({ cards: ["a", "b"] }) });

    await waitFor(() => expect(posted.bodies).toEqual([{ cards: ["a"] }, { cards: ["a", "b"] }]));
    await waitFor(() => expect(posted.open()).toBe(1));
  });

  it("tells nothing of a posted feed closed as its answer came, though the answer opened with items", async () => {
    const posted = postedFeed<string>("/posted", body => [JSON.stringify(body)]);
    const seen: string[] = [];
    let opens = 0;

    network.use(posted.handler);

    const { rerender } = renderHook(
      ({ body }) =>
        useEventFeed<string>("/posted", { onItem: item => seen.push(item), onOpen: () => (opens += 1) }, body),
      { initialProps: { body: '"first"' } },
    );

    // Its body changes before the first answer is read.
    rerender({ body: '"second"' });

    await waitFor(() => expect(seen).toEqual(['"second"']));
    await act(() => new Promise(resolve => setTimeout(resolve, 50)));
    expect([seen, opens]).toEqual([['"second"'], 1]);
  });

  it("connects a posted feed again a second after it ended, as after a failure", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });

    const posted = postedFeed<number>("/posted");

    network.use(posted.handler);

    const { result } = renderHook(() => useEventFeed<number>("/posted", { onItem: () => {} }, "{}"));

    await waitFor(() => expect(posted.open()).toBe(1));
    act(() => posted.end());
    await waitFor(() => expect(result.current.isDown).toBe(true));
    expect(posted.bodies).toHaveLength(1);

    await act(() => vi.advanceTimersByTimeAsync(1_000));

    await waitFor(() => expect(posted.open()).toBe(1));
    await waitFor(() => expect(result.current.isDown).toBe(false));
    expect(posted.bodies).toHaveLength(2);
  });

  it("waits longer at each answer of a posted feed that is no event stream, as a proxy's page of its own", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });

    let calls = 0;

    network.use(
      http.post("*/posted", () => {
        calls += 1;

        return new Response("<html>Sign in</html>", { headers: { "Content-Type": "text/html" } });
      }),
    );

    const { result } = renderHook(() => useEventFeed<number>("/posted", { onItem: () => {} }, "{}"));

    await waitFor(() => expect(result.current.isDown).toBe(true));
    expect(calls).toBe(1);

    await act(() => vi.advanceTimersByTimeAsync(1_000));
    await waitFor(() => expect(calls).toBe(2));

    // Two seconds after the second, not one: the page that answered is no stream that opened.
    await act(() => vi.advanceTimersByTimeAsync(1_000));
    expect(calls).toBe(2);
    await act(() => vi.advanceTimersByTimeAsync(1_000));
    await waitFor(() => expect(calls).toBe(3));
  });

  it("closes the feed as the component goes, and connects nothing after", () => {
    vi.useFakeTimers();

    const { unmount } = renderHook(() => useEventFeed("/feed", { onItem: () => {} }));

    act(() => sourcesOf("/feed")[0]?.fail());
    unmount();
    act(() => {
      vi.advanceTimersByTime(60_000);
    });

    expect(sourcesOf("/feed")).toHaveLength(1);
  });
});
