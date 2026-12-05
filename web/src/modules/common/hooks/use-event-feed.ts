import { useEffect, useEffectEvent, useState } from "react";
import { keepEvents } from "#libs/api";

/** What the reader of a feed is told. */
export type FeedHandlers<T> = {
  /** Each item of the feed. */
  onItem: (item: T) => void;
  /** The feed is open, at first or again: what changed before it is not in it. */
  onOpen?: () => void;
  /** The feed was lost: it is connected again, and `onOpen` told once it is. */
  onDown?: () => void;
  /** The feed was closed, as the tab is hidden, its URL changes or the component goes. */
  onClose?: () => void;
  /** The server refused a feed given a `body` with a 401: the session is gone, and it is not connected again. */
  onUnauthorized?: () => void;
  /**
   * The server refused a feed given a `body` with another 4xx, which the same body would get again: it is not
   * connected again on its own, only as the body changes or the tab is shown again, as any feed closed while hidden.
   */
  onRefused?: () => void;
};

/**
 * Follows the `Events` feed at `url`, which does not end, with `keepEvents`: connected again however it is lost, after a
 * wait from a second doubled up to 30, and closed while the tab is hidden, as nobody reads it; none for a `null` url.
 * The handlers are the latest render's: changing them does not connect again.
 *
 * A feed given a `body` is a `POST` of it, as JSON, whose answer is the stream: it connects again as the body changes,
 * so the body is written the same way for the same request, as a canonical string.
 *
 * A feed about what the server holds writes the query cache, which it invalidates or sets, and keeps no copy of its
 * own (ADR 0002, decision 3).
 *
 * @returns Whether the feed is lost, so that what it keeps up to date may be stale until it is back.
 */
export function useEventFeed<T>(url: string | null, handlers: FeedHandlers<T>, body?: string): { isDown: boolean } {
  const [isDown, setDown] = useState(false);

  const opened = useEffectEvent(() => {
    setDown(false);
    handlers.onOpen?.();
  });

  const lost = useEffectEvent(() => {
    setDown(true);
    handlers.onDown?.();
  });

  const closed = useEffectEvent(() => {
    setDown(false);
    handlers.onClose?.();
  });

  const received = useEffectEvent((item: T) => handlers.onItem(item));

  const refused = useEffectEvent(() => {
    setDown(true);
    handlers.onUnauthorized?.();
  });

  const rejected = useEffectEvent(() => {
    setDown(true);
    handlers.onRefused?.();
  });

  useEffect(() => {
    if (url === null) {
      return;
    }

    let stop: (() => void) | undefined;

    const open = () => {
      stop ??= keepEvents<T>(
        url,
        {
          onItem: item => received(item),
          onOpen: () => opened(),
          onDown: () => lost(),
          onUnauthorized: () => refused(),
          onRefused: () => rejected(),
        },
        body === undefined ? undefined : { method: "POST", headers: { "Content-Type": "application/json" }, body },
      );
    };

    const close = () => {
      stop?.();
      stop = undefined;
      closed();
    };

    const sync = () => (document.hidden ? close() : open());

    sync();
    document.addEventListener("visibilitychange", sync);

    return () => {
      document.removeEventListener("visibilitychange", sync);
      close();
    };
  }, [url, body]);

  return { isDown };
}
