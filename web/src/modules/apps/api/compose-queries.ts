import { getComposeBatchesQueryOptions } from "#libs/api";
import { dockerPollMs } from "#modules/common/api/docker-queries.ts";
import { readValue } from "#modules/common/helpers/read-value.ts";

/** The reads of the compose commands. */
export const composeQueries = {
  /**
   * The batches the server runs or ran last, whichever page started them: polled as the Docker reads are, and read
   * again as one this page started opens and ends.
   */
  batches: () => getComposeBatchesQueryOptions({ query: { refetchInterval: dockerPollMs, select: readValue } }),
};
