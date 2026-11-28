// How the page writes a moment, in English: `Nov 28, 2026, 10:42:07 AM`.

const dateTimeFormat = new Intl.DateTimeFormat("en", { dateStyle: "medium", timeStyle: "medium" });

/** `time`, a time of the server in RFC 3339, as a medium date and time. */
export function dateTime(time: string): string {
  return dateTimeFormat.format(new Date(time));
}
