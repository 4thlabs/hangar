import { queryOptions, skipToken } from "@tanstack/react-query";
import type { Change, Follow, ShownCardInput, ShownVersion } from "#libs/api";

/**
 * A value a page shows, as the follow stream names it, a card by its service and its placement's key alone: a page
 * shows one read of each placement, so the read a `Change` names too tells no two of its cards apart.
 */
export type Shown =
  | { [Kind in Exclude<Change["kind"], "card">]: { kind: Kind } }[Exclude<Change["kind"], "card">]
  | { kind: "card"; service: ShownCardInput["service"]; widget: string };

/** What the stream says of a value, by `Change` or by a read's `versions`, as the page names it. */
export function shownOf(named: Change | ShownVersion): Shown {
  return named.kind === "card" ? { kind: "card", service: named.service, widget: named.widget } : { kind: named.kind };
}

/** What the stream names a card the page follows. */
export function shownCard(card: ShownCardInput): Shown {
  return { kind: "card", service: card.service, widget: card.widget };
}

/**
 * Every value a follow stream opened with `follow` tells, whose state comes first as it opens: the Docker values and
 * the batches, which the server tells every stream, the swarm when the body asks, and each card it names.
 */
export function followedShown({ cards = [], swarm }: Partial<Follow>): Shown[] {
  const swarmShown: Shown[] = swarm === true ? [{ kind: "swarm" }] : [];

  return [
    { kind: "containers" },
    { kind: "images" },
    { kind: "overview" },
    { kind: "batches" },
    ...swarmShown,
    ...cards.map(shownCard),
  ];
}

/** What the reads of the Docker routes show, as the stream names it. */
export const dockerShown = {
  /** The apps and each app's detail: their containers, and the updates the image check found. */
  projects: [{ kind: "containers" }, { kind: "images" }],
  /** The usage of the host. */
  overview: [{ kind: "overview" }],
} as const satisfies Record<string, readonly Shown[]>;

/**
 * What the stream last told of a value: whether its route fails, and the version the server keeps, none if it fails.
 */
export type Told = { failing: boolean; version: string | null };

/** The key of what the stream last told of `shown`, apart from the server's reads. */
function followKey(shown: Shown) {
  return shown.kind === "card" ? ["follow", shown.kind, shown.service, shown.widget] : ["follow", shown.kind];
}

/**
 * What the page's follow stream tells of what it shows, kept in the query cache by the stream alone and read from
 * nowhere else (#267).
 */
export const followQueries = {
  /**
   * What the stream last told of `shown`, under a key apart from the server's reads: unknown until it tells it, and
   * kept as it was while the stream is closed.
   */
  of: (shown: Shown) => queryOptions<Told>({ queryKey: followKey(shown), queryFn: skipToken }),
};
