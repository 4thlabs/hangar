import { afterEach, describe, expect, it, vi } from "vitest";
import { readEvents } from "./server-events.ts";

const encoder = new TextEncoder();

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("readEvents", () => {
  it("tells nothing of a chunk read after the stream was closed, though its body still answers", async () => {
    const items: number[] = [];
    let stop = () => {};
    let pulls = 0;

    // A body that ignores the abort, as msw's for a fetch it answered already: the second chunk comes after it.
    const body = new ReadableStream<Uint8Array>({
      pull(controller) {
        pulls += 1;

        if (pulls === 1) {
          controller.enqueue(encoder.encode("data: 1\n\n"));
        } else if (pulls === 2) {
          stop();
          controller.enqueue(encoder.encode("data: 2\n\n"));
        }
      },
    });

    vi.stubGlobal("fetch", () =>
      Promise.resolve(new Response(body, { headers: { "Content-Type": "text/event-stream" } })),
    );

    stop = readEvents<number>("/posted", { onItem: item => items.push(item) }, { method: "POST" });

    await vi.waitFor(() => expect(pulls).toBeGreaterThanOrEqual(2));
    await new Promise(resolve => setTimeout(resolve, 20));

    expect(items).not.toContain(2);
  });
});
