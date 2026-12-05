import { getComposeBatchesQueryOptions } from "#libs/api";
import { valueRead } from "#modules/common/api/value-read.ts";

/** The reads of the compose commands. */
export const composeQueries = {
  /**
   * The batches the server runs or ran last, whichever page started them: read again as the page's follow stream says
   * one starts or ends, and as one this page started opens and ends.
   */
  batches: () => valueRead(getComposeBatchesQueryOptions()),
};
