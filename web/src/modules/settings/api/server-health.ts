import { ApiError, getHealthCheckUrl, type ServerHealth } from "#libs/api";

/**
 * `/health`, read anew, apart from the cache: the server that answers, which an update of Hangar may replace. It is
 * checked, not cast, as the server that answers may be another version than the page's, or no server of Hangar's at
 * all: a proxy's 502, its 404 or its HTML page while Hangar restarts.
 *
 * @throws An `ApiError` for an answer other than a 200, an `Error` for one that is not `ServerHealth`'s JSON, as the
 *   page of a proxy, or a failure of `fetch`, as a refused connection or an abort by `signal`.
 */
export async function readServerHealth(signal?: AbortSignal): Promise<ServerHealth> {
  const response = await fetch(getHealthCheckUrl(), { cache: "no-store", signal: signal ?? null });

  if (!response.ok) {
    throw await ApiError.read(response);
  }

  const health: unknown = await response.json();

  if (!isServerHealth(health)) {
    throw new Error("/api/health answered no health of Hangar's");
  }

  return health;
}

/** Whether `value` has the fields of `ServerHealth`. */
function isServerHealth(value: unknown): value is ServerHealth {
  return (
    typeof value === "object" &&
    value !== null &&
    "version" in value &&
    typeof value.version === "string" &&
    "startedAt" in value &&
    typeof value.startedAt === "string"
  );
}
