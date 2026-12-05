import {
  getServicesBackrestQueryOptions,
  getServicesBeszelQueryOptions,
  getServicesFinnhubQueryOptions,
  getServicesForgejoQueryOptions,
  getServicesFrigateQueryOptions,
  getServicesGithubQueryOptions,
  getServicesGluetunQueryOptions,
  getServicesJellyfinQueryOptions,
  getServicesMinifluxQueryOptions,
  getServicesTcgCollectorQueryOptions,
  type ServicesBackrestParams,
  type ServicesBeszelParams,
  type ServicesFinnhubParams,
  type ServicesForgejoParams,
  type ServicesFrigateParams,
  type ServicesGithubParams,
  type ServicesGluetunParams,
  type ServicesJellyfinParams,
  type ServicesMinifluxParams,
  type ServicesTcgCollectorParams,
  type ShownCardInput,
} from "#libs/api";
import { valueRead } from "#modules/common/api/value-read.ts";

/** What every read of a service is given: no retry, and the card it is of, which the page follows while it shows it. */
function serviceRead(card: ShownCardInput) {
  return { retry: false, meta: { followed: card } } as const;
}

/**
 * The reads of the services the widgets show, one per service: each takes the placement's key and the read of its card,
 * the parts it shows, which `useServiceRead` gives back. Followed while active: the server keeps the card loaded and
 * the page's follow stream says when to read it again. Not asked again on a failure: the server has tried its service
 * twice already, and serves its last answer for ever, until the server restarts. A card with no answer yet shows its
 * error at once rather than seconds later; one that has data keeps it, as its `QueryRegion` does. Each gives its card
 * alone: the version it was built from stays in the cache's data.
 */
export const servicesQueries = {
  backrest: (widget: string, read: ServicesBackrestParams) =>
    valueRead(
      getServicesBackrestQueryOptions(widget, read, { query: serviceRead({ service: "backrest", widget, read }) }),
    ),
  beszel: (widget: string, read: ServicesBeszelParams) =>
    valueRead(getServicesBeszelQueryOptions(widget, read, { query: serviceRead({ service: "beszel", widget, read }) })),
  finnhub: (widget: string, read: ServicesFinnhubParams) =>
    valueRead(
      getServicesFinnhubQueryOptions(widget, read, { query: serviceRead({ service: "finnhub", widget, read }) }),
    ),
  forgejo: (widget: string, read: ServicesForgejoParams) =>
    valueRead(
      getServicesForgejoQueryOptions(widget, read, { query: serviceRead({ service: "forgejo", widget, read }) }),
    ),
  frigate: (widget: string, read: ServicesFrigateParams) =>
    valueRead(
      getServicesFrigateQueryOptions(widget, read, { query: serviceRead({ service: "frigate", widget, read }) }),
    ),
  github: (widget: string, read: ServicesGithubParams) =>
    valueRead(getServicesGithubQueryOptions(widget, read, { query: serviceRead({ service: "github", widget, read }) })),
  gluetun: (widget: string, read: ServicesGluetunParams) =>
    valueRead(
      getServicesGluetunQueryOptions(widget, read, { query: serviceRead({ service: "gluetun", widget, read }) }),
    ),
  jellyfin: (widget: string, read: ServicesJellyfinParams) =>
    valueRead(
      getServicesJellyfinQueryOptions(widget, read, { query: serviceRead({ service: "jellyfin", widget, read }) }),
    ),
  miniflux: (widget: string, read: ServicesMinifluxParams) =>
    valueRead(
      getServicesMinifluxQueryOptions(widget, read, { query: serviceRead({ service: "miniflux", widget, read }) }),
    ),
  tcgCollector: (widget: string, read: ServicesTcgCollectorParams) =>
    valueRead(
      getServicesTcgCollectorQueryOptions(widget, read, {
        query: serviceRead({ service: "tcg-collector", widget, read }),
      }),
    ),
};
