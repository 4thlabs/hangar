/**
 * The value of a read a follow stream tells the changes of, which answers it beside the versions it was built from:
 * the `select` of those reads, so that their readers take the value alone. The versions stay in the cache's data.
 */
export function readValue<T>(read: { value: T }): T {
  return read.value;
}
