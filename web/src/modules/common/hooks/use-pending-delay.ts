import { useRouter } from "@tanstack/react-router";

/**
 * How long a wait shows nothing, as a CSS time: the router's `defaultPendingMs`, which it waits before it shows its
 * pending component in place of a page whose loader has not settled. A wait inside a page already shown, as a sheet's
 * or a file of the app editor, keeps the same delay, so that one value says when a wait shows.
 */
export function usePendingDelay(): string {
  const { defaultPendingMs = 0 } = useRouter().options;

  return `${defaultPendingMs}ms`;
}
