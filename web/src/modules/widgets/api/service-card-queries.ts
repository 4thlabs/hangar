import type { QueryKey } from "@tanstack/react-query";

/**
 * Every read of the card placed as `widget` of `service`, as its route names it (`tcg-collector`), whatever it asks:
 * the start of their keys, which orval splits by the route's path. Apart from `servicesQueries`, so that the frame,
 * whose follow stream reads cards again, does not load every service's options with it.
 */
export function serviceCardQueries(service: string, widget: string): QueryKey {
  return ["api", "services", service, widget];
}
