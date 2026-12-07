import { cn } from "cn";
import { ChevronDownIcon, ChevronRightIcon } from "lucide-react";
import { useEffect, useRef } from "react";
import type { ProjectService } from "#libs/api";
import { ContainerStatus } from "#modules/apps/components/container-status.tsx";
import { LogsSheet } from "#modules/apps/components/logs-sheet.tsx";
import { appsLabels } from "#modules/apps/helpers/apps-labels.ts";
import { formatPercent, formatSize, noMetrics } from "#modules/apps/helpers/metric-format.ts";
import { statusDotClasses } from "#modules/apps/helpers/project-status.ts";
import type { ContainerStats } from "#modules/apps/hooks/use-docker-stats.ts";
import type { LiveProject } from "#modules/apps/hooks/use-live-project.ts";
import { FadeIn, Pending } from "#modules/common/components/pending.tsx";
import { RenderRegion } from "#modules/common/components/region.tsx";
import { describeError } from "#modules/common/helpers/error-message.ts";
import { Alert, AlertAction, AlertDescription, AlertTitle } from "#modules/common/ui/alert.tsx";
import { Button } from "#modules/common/ui/button.tsx";
import { m } from "#paraglide/messages.js";

/** Which service of the panel is unfolded, held by the page, and what a click on a service's row does. */
export type ServiceSelection = {
  /** The service unfolded, if any */
  expanded: string | null;
  /** The service to scroll to: each new object scrolls to it again, unfolded already or not */
  revealed: { service: string } | null;
  onSelect: (service: string) => void;
};

type ServicesPanelProps = {
  live: LiveProject;
  selection: ServiceSelection;
  /** A part of a page waiting for its first read, as the app editor's: its loader waits the page's delay. */
  page?: boolean;
};

/**
 * An app's services as Docker runs them, each unfolding into its containers with their usage and their logs, for a
 * page that shows them beside something else, as the editor beside the app's files. The page holds which one is
 * unfolded, so that another of its pieces may unfold one too.
 *
 * A failed read shows why alone, never the services read before it (`live.detail`); an app that is not installed,
 * `docker.unknown_project`, runs nothing and says so.
 */
export function ServicesPanel({ live, selection, page = false }: ServicesPanelProps) {
  const { query, detail, isNotInstalled } = live;
  const isReading = !query.error && !detail;

  return (
    <section aria-label={m.apps_services_label()} className="flex flex-col gap-1 rounded-lg border border-input p-1.5">
      <p className="px-2 pt-1 text-xs font-medium text-muted-foreground">{m.apps_services_title()}</p>
      <RenderRegion failure={m.apps_services_read_failed()} resetKey={query.dataUpdatedAt}>
        <FadeIn>
          {isNotInstalled && <Note>{m.apps_services_not_installed()}</Note>}
          {query.error && !isNotInstalled && (
            <Alert variant="destructive">
              <AlertTitle>{m.apps_services_read_failed()}</AlertTitle>
              <AlertDescription>{describeError(query.error)}</AlertDescription>
              <AlertAction>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={query.isRefetching}
                  onClick={() => void query.refetch()}
                >
                  {m.common_actions_retry()}
                </Button>
              </AlertAction>
            </Alert>
          )}
          {detail?.services.length === 0 && <Note>{m.apps_services_absent()}</Note>}
          {detail && detail.services.length > 0 && (
            <ul className="flex flex-col">
              {detail.services.map(service => (
                <ServiceRow
                  key={service.name}
                  project={live.project}
                  service={service}
                  stats={live.stats}
                  isExpanded={service.name === selection.expanded}
                  revealed={selection.revealed}
                  onSelect={() => selection.onSelect(service.name)}
                />
              ))}
            </ul>
          )}
        </FadeIn>
        {isReading && <Pending className="h-7" label={m.apps_services_reading()} page={page} />}
      </RenderRegion>
    </section>
  );
}

/** A line of the panel that is no service. */
function Note({ children }: { children: string }) {
  return <p className="px-2 pb-1 text-sm text-muted-foreground">{children}</p>;
}

type ServiceRowProps = {
  project: string;
  service: ProjectService;
  stats: ContainerStats;
  isExpanded: boolean;
  /** The last service asked to be scrolled to, which may be this one */
  revealed: { service: string } | null;
  onSelect: () => void;
};

/** A service: how it runs and how many of its containers run, unfolding into them, and scrolled to when asked. */
function ServiceRow({ project, service, stats, isExpanded, revealed, onSelect }: ServiceRowProps) {
  const row = useRef<HTMLLIElement>(null);
  const Chevron = isExpanded ? ChevronDownIcon : ChevronRightIcon;

  // Asked from elsewhere, as a mark of the compose file, it may sit out of sight.
  useEffect(() => {
    if (revealed?.service === service.name) {
      row.current?.scrollIntoView({ block: "nearest" });
    }
  }, [revealed, service.name]);

  return (
    <li ref={row}>
      <button
        type="button"
        aria-expanded={isExpanded}
        title={appsLabels.status[service.status]()}
        className="flex w-full items-center gap-1.5 rounded-md px-2 py-1 text-left font-mono text-sm text-muted-foreground hover:bg-muted hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none [&_svg]:size-3.5 [&_svg]:shrink-0"
        onClick={onSelect}
      >
        <Chevron />
        <span className={cn("size-2 shrink-0 rounded-full", statusDotClasses[service.status])} aria-hidden />
        <span className="truncate">{service.name}</span>
        <span className="ml-auto pl-1.5 text-xs tabular-nums">
          {service.runningCount}/{service.containers.length}
        </span>
      </button>
      {isExpanded && (
        <ul className="flex flex-col gap-1 py-1 pl-6">
          {service.containers.map(container => {
            const metrics = stats[container.id] ?? noMetrics;

            return (
              <li key={container.id} className="flex flex-col gap-1 rounded-md bg-muted/50 px-2 py-1.5 text-xs">
                <div className="flex items-center gap-2">
                  <span className="truncate font-medium" title={container.name}>
                    {container.name}
                  </span>
                  <span className="ml-auto shrink-0">
                    <ContainerStatus container={container} />
                  </span>
                </div>
                <div className="flex items-center gap-2 text-muted-foreground tabular-nums">
                  <span>{formatPercent(metrics.cpuPercent)}</span>
                  <span>{formatSize(metrics.memoryUsage)}</span>
                  <span className="ml-auto">
                    <LogsSheet project={project} container={container} />
                  </span>
                </div>
              </li>
            );
          })}
        </ul>
      )}
    </li>
  );
}
