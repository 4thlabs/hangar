import type { QueryKey, UseQueryOptions } from "@tanstack/react-query";
import type { ShownVersion } from "#libs/api";
import { readValue } from "#modules/common/helpers/read-value.ts";

/** What a read a follow stream tells the changes of answers: its value, and the versions it was built from. */
export type VersionedAnswer<Value> = { value: Value; versions: ShownVersion[] };

/**
 * `read`, orval's options of such a read, with the `select` that gives its value alone. Its key stays tagged with the
 * answer, which the cache holds, so that `getQueryData` and `setQueryData` on it are typed as what they hold: orval
 * tags it with what `select` gives.
 */
export function valueRead<Value, Failure, Key extends QueryKey>(
  read: UseQueryOptions<VersionedAnswer<Value>, Failure> & { queryKey: Key },
): UseQueryOptions<VersionedAnswer<Value>, Failure, Value> & { queryKey: Key } {
  return { ...read, select: readValue };
}
