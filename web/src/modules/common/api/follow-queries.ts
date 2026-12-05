import { queryOptions, skipToken } from "@tanstack/react-query";
import type { Change, ShownCard } from "#libs/api";

/** `Change` with no `failing`, each of its kinds kept apart. */
type WithoutFailing<Each> = Each extends unknown ? Omit<Each, "failing"> : never;

/** A value a page shows, as the follow stream names it: a change, without what it says of the value. */
export type Shown = WithoutFailing<Change>;

/** What the stream names a card the page follows. */
export function shownCard(card: ShownCard): Shown {
  return { kind: "card", service: card.service, widget: card.widget };
}

/** What a follow body names: the cards, by their service and widget, and whether the swarm is followed. */
type Followed = { cards?: readonly { service: string; widget: string }[]; swarm?: boolean };

/**
 * Every value a follow stream opened with `follow` tells, whose state comes first as it opens: the Docker values and
 * the batches, which the server tells every stream, the swarm when the body asks, and each card it names.
 */
export function followedShown({ cards = [], swarm }: Followed): Shown[] {
  const swarmShown: Shown[] = swarm === true ? [{ kind: "swarm" }] : [];
  const cardsShown = cards.map(({ service, widget }): Shown => ({ kind: "card", service, widget }));

  return [
    { kind: "containers" },
    { kind: "images" },
    { kind: "overview" },
    { kind: "batches" },
    ...swarmShown,
    ...cardsShown,
  ];
}

/** What the reads of the Docker routes show, as the stream names it. */
export const dockerShown = {
  /** The apps and each app's detail: their containers, and the updates the image check found. */
  projects: [{ kind: "containers" }, { kind: "images" }],
  /** The usage of the host. */
  overview: [{ kind: "overview" }],
} as const satisfies Record<string, readonly Shown[]>;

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
   * Whether the last reload of `shown` failed, as the stream last told: `true` from a failed reload to the next that
   * succeeds, while the page keeps its last value. Unknown until the stream tells it, and kept as it was while the
   * stream is closed.
   */
  failing: (shown: Shown) => queryOptions<boolean>({ queryKey: followKey(shown), queryFn: skipToken }),
};
