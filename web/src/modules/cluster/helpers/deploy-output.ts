import type { ErrorDetail, StackDeployEvent } from "#libs/api";

/** A stack's deploy as its events tell it: its command line, its lines, and how it ended, once it did. */
export type DeployOutput = {
  commandLine: string | null;
  lines: readonly string[];
  /** `null` while it runs; its error, `null` when it succeeded, once it ended. */
  end: { error: ErrorDetail | null } | null;
};

/** The most lines of a deploy the page keeps. */
const maxLines = 2_000;

/** A deploy before its first event. */
export const emptyDeployOutput: DeployOutput = { commandLine: null, lines: [], end: null };

/** `output`, then `events`, which came in that order. */
export function applyDeployEvents(output: DeployOutput, events: readonly StackDeployEvent[]): DeployOutput {
  let { commandLine, lines, end } = output;
  const added: string[] = [];

  for (const event of events) {
    switch (event.kind) {
      case "started":
        commandLine = event.commandLine;
        break;
      case "line":
        added.push(event.line);
        break;
      case "end":
        end = { error: event.error ?? null };
        break;
    }
  }

  if (added.length > 0) {
    lines = [...lines, ...added].slice(-maxLines);
  }

  return { commandLine, lines, end };
}
