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
} from "#libs/api";
import { readValue } from "#modules/common/helpers/read-value.ts";

/** What every read of a service is given: no retry. */
const serviceRead = { retry: false } as const;

/**
 * The reads of the services the widgets show, one per service: each takes the placement's key and the read of its card,
 * the parts it shows, which `useServiceRead` gives back. Not asked again on a failure: the server has tried its service
 * twice already, and serves its last answer for ever, until the server restarts. A card with no answer yet shows its
 * error at once rather than seconds later; one that has data keeps it, as its `QueryRegion` does. Each gives its card
 * alone: the version it was built from stays in the cache's data.
 */
export const servicesQueries = {
  backrest: (widget: string, read: ServicesBackrestParams) =>
    getServicesBackrestQueryOptions(widget, read, { query: { ...serviceRead, select: readValue } }),
  beszel: (widget: string, read: ServicesBeszelParams) =>
    getServicesBeszelQueryOptions(widget, read, { query: { ...serviceRead, select: readValue } }),
  finnhub: (widget: string, read: ServicesFinnhubParams) =>
    getServicesFinnhubQueryOptions(widget, read, { query: { ...serviceRead, select: readValue } }),
  forgejo: (widget: string, read: ServicesForgejoParams) =>
    getServicesForgejoQueryOptions(widget, read, { query: { ...serviceRead, select: readValue } }),
  frigate: (widget: string, read: ServicesFrigateParams) =>
    getServicesFrigateQueryOptions(widget, read, { query: { ...serviceRead, select: readValue } }),
  github: (widget: string, read: ServicesGithubParams) =>
    getServicesGithubQueryOptions(widget, read, { query: { ...serviceRead, select: readValue } }),
  gluetun: (widget: string, read: ServicesGluetunParams) =>
    getServicesGluetunQueryOptions(widget, read, { query: { ...serviceRead, select: readValue } }),
  jellyfin: (widget: string, read: ServicesJellyfinParams) =>
    getServicesJellyfinQueryOptions(widget, read, { query: { ...serviceRead, select: readValue } }),
  miniflux: (widget: string, read: ServicesMinifluxParams) =>
    getServicesMinifluxQueryOptions(widget, read, { query: { ...serviceRead, select: readValue } }),
  tcgCollector: (widget: string, read: ServicesTcgCollectorParams) =>
    getServicesTcgCollectorQueryOptions(widget, read, { query: { ...serviceRead, select: readValue } }),
};
