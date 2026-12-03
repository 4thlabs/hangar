import type { ProjectContainer } from "#libs/api";
import { missingValue } from "#libs/format";
import { ContainerStatus } from "#modules/apps/components/container-status.tsx";
import { LogsSheet } from "#modules/apps/components/logs-sheet.tsx";
import { formatPercent, formatSize, noMetrics } from "#modules/apps/helpers/metric-format.ts";
import type { ContainerStats } from "#modules/apps/hooks/use-docker-stats.ts";
import { Progress } from "#modules/common/ui/progress.tsx";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "#modules/common/ui/table.tsx";
import { m } from "#paraglide/messages.js";

type ContainerTableProps = { project: string; containers: readonly ProjectContainer[]; stats: ContainerStats };

/**
 * The width of each live column, its padding included, wide enough for its widest figure as `Intl` writes it, in
 * tabular figures: `12,345.6%`, `1,023.9 MiB / 1,023.9 GiB`, `↓ 1,023.9 MiB · ↑ 1,023.9 MiB` (67, 158 and 190.5 px in
 * Chromium, a `ch` being 8). The table lays its columns out from their widths, so a stats frame, the first one or the
 * next, never moves them.
 */
const liveColumnClasses = {
  cpu: "min-w-[11ch] tabular-nums",
  memory: "min-w-[23ch] tabular-nums",
  network: "min-w-[27ch] tabular-nums",
  disk: "min-w-[27ch] tabular-nums",
};

/** The containers of a service: what each runs, the ports it publishes, its live usage and its log. */
export function ContainerTable({ project, containers, stats }: ContainerTableProps) {
  return (
    <Table>
      <TableHeader>
        <TableRow>
          <TableHead>{m.apps_containers_container()}</TableHead>
          <TableHead>{m.apps_containers_state()}</TableHead>
          <TableHead>{m.apps_containers_image()}</TableHead>
          <TableHead>{m.apps_containers_ports()}</TableHead>
          <TableHead className={liveColumnClasses.cpu}>{m.apps_containers_cpu()}</TableHead>
          <TableHead className={liveColumnClasses.memory}>{m.apps_containers_memory()}</TableHead>
          <TableHead className={liveColumnClasses.network}>{m.apps_containers_network()}</TableHead>
          <TableHead className={liveColumnClasses.disk}>{m.apps_containers_disk()}</TableHead>
          <TableHead>{m.apps_containers_restarts()}</TableHead>
          <TableHead>{m.apps_containers_logs()}</TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        {containers.map(container => (
          <ContainerRow key={container.id} project={project} container={container} stats={stats} />
        ))}
      </TableBody>
    </Table>
  );
}

type ContainerRowProps = { project: string; container: ProjectContainer; stats: ContainerStats };

function ContainerRow({ project, container, stats }: ContainerRowProps) {
  const metrics = stats[container.id] ?? noMetrics;
  const ports = publishedPorts(container);

  return (
    <TableRow>
      <TableCell>
        <div className="flex flex-col gap-0.5">
          <span className="font-medium">{container.name}</span>
          <span className="font-mono text-xs text-muted-foreground">{container.id.slice(0, 12)}</span>
        </div>
      </TableCell>
      <TableCell>
        <ContainerStatus container={container} />
      </TableCell>
      <TableCell className="max-w-64 truncate" title={container.image}>
        {container.image}
      </TableCell>
      <TableCell className="max-w-72 truncate" title={ports}>
        {ports}
      </TableCell>
      <TableCell className={liveColumnClasses.cpu}>{formatPercent(metrics.cpuPercent)}</TableCell>
      <TableCell className={liveColumnClasses.memory}>
        {metrics.memoryUsage === null ? (
          missingValue
        ) : (
          <Progress
            value={Math.min(metrics.memoryPercent ?? 0, 100)}
            aria-label={m.apps_containers_memory_used_by({ name: container.name })}
          >
            <span className="ml-auto text-sm text-muted-foreground tabular-nums">
              {formatSize(metrics.memoryUsage)} / {formatSize(metrics.memoryLimit)}
            </span>
          </Progress>
        )}
      </TableCell>
      <TableCell className={liveColumnClasses.network}>
        ↓ {formatSize(metrics.networkRx)} · ↑ {formatSize(metrics.networkTx)}
      </TableCell>
      <TableCell className={liveColumnClasses.disk}>
        ↓ {formatSize(metrics.blockRead)} · ↑ {formatSize(metrics.blockWrite)}
      </TableCell>
      <TableCell className="text-center tabular-nums">{container.restartCount ?? missingValue}</TableCell>
      <TableCell>
        <LogsSheet project={project} container={container} />
      </TableCell>
    </TableRow>
  );
}

/** How the ports a container publishes read: `0.0.0.0:8080 → 80/tcp`, one per port, or a dash for none. */
function publishedPorts(container: ProjectContainer): string {
  if (container.ports.length === 0) {
    return missingValue;
  }

  return container.ports
    .map(port => `${port.ip || "0.0.0.0"}:${port.publicPort} → ${port.privatePort}/${port.protocol}`)
    .join(", ");
}
