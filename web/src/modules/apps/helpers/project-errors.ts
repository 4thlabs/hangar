import { ApiError } from "#libs/api";

/**
 * Whether `error` is the server's answer for an app that is not installed, by its code, `docker.unknown_project`:
 * never by its status, which a route quoll does not know shares.
 */
export function isUnknownProject(error: unknown): boolean {
  return error instanceof ApiError && error.detail?.code === "docker.unknown_project";
}
