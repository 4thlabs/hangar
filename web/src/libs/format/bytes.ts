// How the page writes a size, in English: `1.5 MiB`.

/** Binary units: the divisor is 1024, so these are KiB, MiB, GiB, not kB, MB, GB. */
const byteUnits = ["B", "KiB", "MiB", "GiB", "TiB"];

const amountFormat = new Intl.NumberFormat("en", { maximumFractionDigits: 1 });

/** A size in bytes, in the largest unit it is at least one of. */
export function bytes(value: number): string {
  if (value <= 0) {
    return "0 B";
  }

  const unit = Math.min(Math.floor(Math.log(value) / Math.log(1024)), byteUnits.length - 1);

  return `${amountFormat.format(value / 1024 ** unit)} ${byteUnits[unit]}`;
}
