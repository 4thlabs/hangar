import type { ProjectService } from "#libs/api";
import { formatBytes, formatPercent } from "#modules/apps/helpers/metric-format.ts";
import { statusDotClasses } from "#modules/apps/helpers/project-status.ts";
import type { ContainerStats } from "#modules/apps/hooks/use-docker-stats.ts";
import type { LiveProject } from "#modules/apps/hooks/use-live-project.ts";

/** What a service's line of a compose file ends with: its text, and the classes of its dot, by how it runs. */
export type ServiceMark = { text: string; dotClassName: string };

/**
 * The mark of each service Docker has containers of, by name: how many of them run, then their CPU and memory once a
 * frame of the stats has them, as `1/2 · 12.0% · 1.5 MiB`.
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

/** The mark of `service`: its count alone before the first frame, and for a stopped service. */
function serviceMark(service: ProjectService, stats: ContainerStats): ServiceMark {
  const count = `${service.runningCount}/${service.containers.length}`;
  const dotClassName = statusDotClasses[service.status];
  const metrics = service.containers.flatMap(container => stats[container.id] ?? []);

  if (metrics.length === 0) {
    return { text: count, dotClassName };
  }

  const cpu = knownSum(metrics.map(metric => metric.cpuPercent));
  const memory = knownSum(metrics.map(metric => metric.memoryUsage));

  return { text: `${count} · ${formatPercent(cpu)} · ${formatBytes(memory)}`, dotClassName };
}

/**
 * The total of the values known, `null` when none is: the first frame of a stream reads the CPU as unknown, which
 * must show as "—", not as "0.0%".
 */
function knownSum(values: readonly (number | null)[]): number | null {
  const known = values.filter(value => value !== null);

  return known.length > 0 ? known.reduce((total, value) => total + value, 0) : null;
}
