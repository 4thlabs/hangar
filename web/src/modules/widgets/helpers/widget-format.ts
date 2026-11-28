// Numbers as the widgets write them, in English: `1,234`, `3 repos`. A size is `#libs/format`'s `bytes`.

const integerFormat = new Intl.NumberFormat("en", { maximumFractionDigits: 0 });

/** A whole number, its thousands grouped. */
export function formatInteger(value: number) {
  return integerFormat.format(value);
}

/** `count` of a thing, in its singular or plural: `1 repo`, `3 repos`. */
export function formatCount(count: number, one: string, other: string) {
  return `${formatInteger(count)} ${count === 1 ? one : other}`;
}
