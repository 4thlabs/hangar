import { useEffect, useEffectEvent, useState } from "react";
import { readEvents } from "#libs/api";

/**
 * Where a stream that ends is: `connecting` until its answer opens it, and before any read; `ended` once its end came,
 * or once it closed without one when none is required; `error` once it failed, or closed before an end it requires.
 */
export type StreamStatus = "connecting" | "connected" | "ended" | "error";

/** How a stream's items make its state, and what it is told. */
export type StreamOptions<T, S> = {
  /** The state after `items`, which came in that order, from `state`. Called once a frame at most, not once an item. */
  fold: (state: S, items: readonly T[]) => S;
  /** Whether `item` is the stream's last, which the server sends as it ends it. */
  isEnd: (item: T) => boolean;
  /** Whether a stream that closes without its end failed, its work cut short: a command's output, not a log's. */
  requiresEnd?: boolean;
  /** The stream is open: the server answered. */
  onOpen?: () => void;
  /** The stream's end came. */
  onEnd?: () => void;
  /** The stream failed: its answer was refused or lost, or it closed before an end it requires. */
  onFail?: () => void;
};

/** The most items that wait for a frame before they are folded all the same: a hidden tab runs no frame. */
const maxWaiting = 500;

/** What a stream reader tells of the stream it reads. */
type StreamListener<T> = {
  /** The stream is open. */
  onOpen: () => void;
  /** Whether `item` is the stream's last. */
  isEnd: (item: T) => boolean;
  /** Items came, in that order: once a frame at most, unless `maxWaiting` of them wait, or the stream is over. */
  onItems: (items: readonly T[]) => void;
  /** The stream's end came, its items told. */
  onEnd: () => void;
  /** The stream closed with no end, its items told: the error of a failure, or nothing when the server closed it. */
  onClose: (error?: unknown) => void;
};

/**
 * Reads the streams of one `useEventStream`, one at a time, with `readEvents`. A read starts from a click too, where an
 * effect event may not be called: an effect of the hook listens, and calls the hook's events with what it is told.
 *
 * @returns `listen(listener)`, which tells `listener` the streams read until the function it returns is called, which
 *   stops the one read; `read(url, request)`, which reads the stream at `url`, the last one stopped; and `stop`, which
 *   stops reading, if a stream is read.
 */
function createStreamReader<T>() {
  let listener: StreamListener<T> | null = null;
  let stopCurrent = () => {};

  const stop = () => {
    stopCurrent();
    stopCurrent = () => {};
  };

  const listen = (added: StreamListener<T>) => {
    listener = added;

    return () => {
      stop();
      listener = null;
    };
  };

  const read = (url: string, request: RequestInit) => {
    stop();

    let waiting: T[] = [];
    let frame: number | undefined;
    let hasEnded = false;

    const tellWaiting = () => {
      if (waiting.length === 0) {
        return;
      }

      const items = waiting;

      waiting = [];
      listener?.onItems(items);
    };

    const cancelFrame = () => {
      if (frame !== undefined) {
        cancelAnimationFrame(frame);
        frame = undefined;
      }
    };

    const tellNow = () => {
      cancelFrame();
      tellWaiting();
    };

    const close = readEvents<T>(
      url,
      {
        onOpen: () => listener?.onOpen(),
        onItem: item => {
          waiting.push(item);

          if (listener?.isEnd(item)) {
            hasEnded = true;
            tellNow();
            listener.onEnd();

            return;
          }

          if (waiting.length >= maxWaiting) {
            tellWaiting();
          }

          frame ??= requestAnimationFrame(() => {
            frame = undefined;
            tellWaiting();
          });
        },
        onEnd: error => {
          tellNow();

          if (!hasEnded) {
            listener?.onClose(error);
          }
        },
      },
      request,
    );

    stopCurrent = () => {
      cancelFrame();
      close();
    };
  };

  return { listen, read, stop };
}

/**
 * Reads `Events` streams that end, one at a time, with `readEvents`: a log followed to its container's end, a command's
 * output. Each item is folded into the state, which is rendered once a frame, not once an item, as the items come in
 * bursts. Nothing connects again: a stream that is lost has `error` as its status, with its `failure`, and `read`
 * starts it over. Closing a stream, by `stop`, by another `read` or as the component goes, stops nothing on the server.
 *
 * `read` is called from a click or an effect, never from a render. The options are the latest render's.
 *
 * @param initial The state before any read.
 * @returns The state, its setter (to clear it), the status, why the stream failed (`null` for a stream cut short
 *   before its end, or none failed), `reset(seed)`, which puts the state before a read back, during a render too,
 *   `read(url, seed, request?)`, which reads the stream at `url` from `seed`, a `GET` unless `request` says otherwise,
 *   and `stop`.
 */
export function useEventStream<T, S>(initial: S | (() => S), options: StreamOptions<T, S>) {
  const [state, setState] = useState(initial);
  const [status, setStatus] = useState<StreamStatus>("connecting");
  const [failure, setFailure] = useState<unknown>(null);
  const [reader] = useState(() => createStreamReader<T>());

  const opened = useEffectEvent(() => {
    setStatus("connected");
    options.onOpen?.();
  });

  const isLast = useEffectEvent((item: T) => options.isEnd(item));

  // Folded into the state as it is, not into a copy of the reader's own: a state set meanwhile, as a log cleared, is
  // the one the next items join.
  const received = useEffectEvent((items: readonly T[]) => setState(current => options.fold(current, items)));

  const ended = useEffectEvent(() => {
    setStatus("ended");
    options.onEnd?.();
  });

  const closed = useEffectEvent((error: unknown) => {
    if (error === undefined && !options.requiresEnd) {
      setStatus("ended");

      return;
    }

    setStatus("error");
    setFailure(error ?? null);
    options.onFail?.();
  });

  useEffect(
    () =>
      reader.listen({
        onOpen: () => opened(),
        isEnd: item => isLast(item),
        onItems: items => received(items),
        onEnd: () => ended(),
        onClose: error => closed(error),
      }),
    [reader],
  );

  // The state before a read: `seed`, connecting, no failure. Called by `read`, or during a render, for a reader whose
  // input changed, so that no frame shows the last read's state under the new one.
  const reset = (seed: S) => {
    setState(seed);
    setStatus("connecting");
    setFailure(null);
  };

  // The effects that read a stream list `read` and `stop`: the compiler keeps them the same from render to render.
  const read = (url: string, seed: S, request: RequestInit = {}) => {
    reset(seed);
    reader.read(url, request);
  };

  const stop = () => reader.stop();

  return { state, setState, status, failure, reset, read, stop };
}
