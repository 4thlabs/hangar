// How the page writes a moment, in English: `Nov 28, 2026, 10:42:07 AM`, or `Nov 28, 2026, 10:42 AM` where the
// seconds do not matter.

const dateTimeFormat = new Intl.DateTimeFormat("en", { dateStyle: "medium", timeStyle: "medium" });

const shortDateTimeFormat = new Intl.DateTimeFormat("en", { dateStyle: "medium", timeStyle: "short" });

/** `time`, a time of the server in RFC 3339, as a medium date and a time to the second. */
export function dateTime(time: string): string {
  return dateTimeFormat.format(new Date(time));
}

/** `time`, a time of the server in RFC 3339, as a medium date and a time to the minute. */
export function shortDateTime(time: string): string {
  return shortDateTimeFormat.format(new Date(time));
}
