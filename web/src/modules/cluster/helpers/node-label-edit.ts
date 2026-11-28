import type { NodeLabelChanges } from "#libs/api";

/** One line of the labels dialog. `id` keeps the line's React key while lines come and go. */
export type NodeLabelRow = { id: number; key: string; value: string };

/** Why a line of the labels dialog cannot be saved. */
export type NodeLabelProblem = "invalid" | "duplicate";

/** The constraint the dialog shows while no line has a value to show it with. */
const exampleConstraint = "node.labels.disk == ssd";

/**
 * A key a placement constraint can name, as the server checks it: swarmkit parses `node.labels.<key>` made of ASCII
 * letters, digits, `-`, `_` and `.`, here from a letter or a digit, up to 128.
 */
const labelKey = /^[A-Za-z0-9][A-Za-z0-9_.-]{0,127}$/;

/** A value of one line, of no control character, up to 255 characters. */
const labelValue = /^\P{Cc}{0,255}$/u;

/** Whether `key` can name a node label. */
export function isLabelKey(key: string): boolean {
  return labelKey.test(key);
}

/** Whether `value` can be a node label's value; empty is allowed, as `docker node update` allows it. */
export function isLabelValue(value: string): boolean {
  return labelValue.test(value);
}

/** The node's labels as lines, by key. */
export function labelRows(labels: Readonly<Record<string, string>>): NodeLabelRow[] {
  return Object.keys(labels)
    .sort((left, right) => left.localeCompare(right))
    .map((key, index) => ({ id: index, key, value: labels[key] ?? "" }));
}

/** A line with neither key nor value, as a new one starts: saving skips it. */
function isBlank(row: NodeLabelRow): boolean {
  return row.key.trim() === "" && row.value.trim() === "";
}

/** What keeps a line from being saved, or `null`. Of the lines sharing a key, the first is valid, the others duplicates. */
export function labelProblem(row: NodeLabelRow, rows: readonly NodeLabelRow[]): NodeLabelProblem | null {
  if (isBlank(row)) {
    return null;
  }

  const key = row.key.trim();

  if (!isLabelKey(key) || !isLabelValue(row.value.trim())) {
    return "invalid";
  }

  return rows.find(other => other.key.trim() === key)?.id === row.id ? null : "duplicate";
}

/**
 * What saving the lines changes on the node: the labels whose value differs, and those no line keeps. A label the lines
 * leave as it was is not sent, so that a change made elsewhere since stands.
 *
 * @param labels The node's labels when the dialog opened.
 */
export function labelChanges(
  labels: Readonly<Record<string, string>>,
  rows: readonly NodeLabelRow[],
): NodeLabelChanges {
  const target = new Map(rows.filter(row => !isBlank(row)).map(row => [row.key.trim(), row.value.trim()]));

  return {
    set: Object.fromEntries([...target].filter(([key, value]) => labels[key] !== value)),
    remove: Object.keys(labels).filter(key => !target.has(key)),
  };
}

/** Whether `changes` changes nothing. */
export function changesNothing(changes: NodeLabelChanges): boolean {
  return Object.keys(changes.set ?? {}).length === 0 && (changes.remove ?? []).length === 0;
}

/**
 * A placement constraint on the first valid line with a value, to show where a label goes: an empty value cannot be
 * matched with `==`.
 */
export function exampleConstraintOf(rows: readonly NodeLabelRow[]): string {
  const example = rows.find(row => row.value.trim() !== "" && labelProblem(row, rows) === null);

  return example ? `node.labels.${example.key.trim()} == ${example.value.trim()}` : exampleConstraint;
}
