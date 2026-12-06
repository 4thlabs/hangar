import type { ProjectService } from "#libs/api";
import { formatPercent, formatSize } from "#modules/apps/helpers/metric-format.ts";
import { statusDotClasses } from "#modules/apps/helpers/project-status.ts";
import type { ContainerStats } from "#modules/apps/hooks/use-docker-stats.ts";
import type { LiveProject } from "#modules/apps/hooks/use-live-project.ts";

/**
 * What a service's line of a compose file ends with: how many of its containers run, their CPU and memory, each figure
 * a dash until a frame of the stats has it, and the classes of its dot, by how it runs.
 */
export type ServiceMark = { count: string; cpu: string; memory: string; dotClassName: string };

/**
 * The mark of each service Docker has containers of, by name: how many of them run, then their CPU and memory, as
 * `1/2 · 12.0% · 1.5 MiB`, and `1/2 · — · —` before a frame of the stats has them.
 *
 * @returns An empty map for an app that is not installed or has no container, none of whose services Docker created;
 *   `null` while Docker tells nothing, read or failed, rather than every service marked as having no container.
 */
export function serviceMarks({
  detail,
  isNotInstalled,
  stats,
}: Pick<LiveProject, "detail" | "isNotInstalled" | "stats">): ReadonlyMap<string, ServiceMark> | null {
  if (isNotInstalled) {
    return new Map();
  }

  if (!detail) {
    return null;
  }

  return new Map(detail.services.map(service => [service.name, serviceMark(service, stats)]));
}

/** The mark of `service`: its figures dashes before the first frame, and for a stopped service. */
function serviceMark(service: ProjectService, stats: ContainerStats): ServiceMark {
  const metrics = service.containers.flatMap(container => stats[container.id] ?? []);

  return {
    count: `${service.runningCount}/${service.containers.length}`,
    cpu: formatPercent(knownSum(metrics.map(metric => metric.cpuPercent))),
    memory: formatSize(knownSum(metrics.map(metric => metric.memoryUsage))),
    dotClassName: statusDotClasses[service.status],
  };
}

/**
 * The total of the values known, `null` when none is: the first frame of a stream reads the CPU as unknown, which
 * must show as "—", not as "0.0%".
 */
function knownSum(values: readonly (number | null)[]): number | null {
  const known = values.filter(value => value !== null);

  return known.length > 0 ? known.reduce((total, value) => total + value, 0) : null;
}
