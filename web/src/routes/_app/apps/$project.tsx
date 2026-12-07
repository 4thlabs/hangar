import { useQuery } from "@tanstack/react-query";
import { createFileRoute, Link, useParams } from "@tanstack/react-router";
import { BoxIcon, CpuIcon, HardDriveIcon, MemoryStickIcon, NetworkIcon, PencilIcon } from "lucide-react";
import type { ProjectDetail, ProjectSummary } from "#libs/api";
import { missingValue } from "#libs/format";
import { backupsQueries } from "#modules/apps/api/backups-queries.ts";
import { composeQueries } from "#modules/apps/api/compose-queries.ts";
import { BackupsCard } from "#modules/apps/components/backups-card.tsx";
import { ComposeDialogs } from "#modules/apps/components/compose-operations.tsx";
import { ProjectActions } from "#modules/apps/components/project-actions.tsx";
import { ServiceCard } from "#modules/apps/components/service-card.tsx";
import { StatCard } from "#modules/apps/components/stat-card.tsx";
import { appsLabels } from "#modules/apps/helpers/apps-labels.ts";
import { availableMemory, type AvailableMemory } from "#modules/apps/helpers/memory-limit.ts";
import { formatPercent, formatSize } from "#modules/apps/helpers/metric-format.ts";
import { isUnknownProject } from "#modules/apps/helpers/project-errors.ts";
import { statusBadgeVariant } from "#modules/apps/helpers/project-status.ts";
import { useComposeCommand } from "#modules/apps/hooks/use-compose-command.ts";
import { useDockerStats } from "#modules/apps/hooks/use-docker-stats.ts";
import { dockerQueries } from "#modules/common/api/docker-queries.ts";
import { dockerShown } from "#modules/common/api/follow-queries.ts";
import { DisconnectedMark } from "#modules/common/components/disconnected-mark.tsx";
import { FadeIn, Pending } from "#modules/common/components/pending.tsx";
import { describeError } from "#modules/common/helpers/error-message.ts";
import { Alert, AlertAction, AlertDescription, AlertTitle } from "#modules/common/ui/alert.tsx";
import { Badge } from "#modules/common/ui/badge.tsx";
import { Button, buttonVariants } from "#modules/common/ui/button.tsx";
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "#modules/common/ui/empty.tsx";
import { m } from "#paraglide/messages.js";

/**
 * `/apps/$project`, one app: its containers, its logs and its compose operations. A page of its own beside the list
 * at `/apps`, `apps/index.tsx`, not a child rendered inside it: the section has no layout route.
 */
export const Route = createFileRoute("/_app/apps/$project")({
  // Warmed, not waited for (ADR 0002, rule 15): from a link's hover, and on a full load before the page's code has
  // come. The client's default `staleTime` keeps them fresh for 15 seconds, so that the page that mounts reads
  // nothing again. The stats are a stream, which the page opens. The backups are read on the navigation alone, not on a
  // hover: their read lists a folder on the disk, which a hover alone must not wake (#256).
  loader: ({ cause, context, params }) => {
    void context.queryClient.prefetchQuery(dockerQueries.project(params.project));
    void context.queryClient.prefetchQuery(dockerQueries.overview());
    void context.queryClient.prefetchQuery(composeQueries.batches());

    if (cause !== "preload") {
      void context.queryClient.prefetchQuery(backupsQueries.status(params.project));
    }
  },
  component: AppDetailPage,
});

/**
 * The usage of the app, four cards shown at once with a dash until their figure comes, and its services once read, a
 * placeholder in their place meanwhile; they hold the stats, so that a frame leaves the header alone.
 */
function AppLiveStats({ detail }: { detail: ProjectDetail | undefined }) {
  const containerIds = detail?.summary.containerIds ?? [];
  const { stats, total } = useDockerStats(containerIds);
  const { data: overview } = useQuery(dockerQueries.overview());
  const bytes = (pick: Parameters<typeof total>[0]) => formatSize(total(pick));
  const limits = containerIds.flatMap(id => (stats[id] ? [stats[id].memoryLimit] : []));

  return (
    <>
      <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
        <StatCard
          title={m.apps_stats_cpu()}
          value={formatPercent(total(metrics => metrics.cpuPercent))}
          detail={m.apps_stats_running_sum()}
          icon={CpuIcon}
        />
        <StatCard
          title={m.apps_stats_memory()}
          value={bytes(metrics => metrics.memoryUsage)}
          detail={memoryDetail(availableMemory(limits, overview?.memory))}
          icon={MemoryStickIcon}
        />
        <StatCard
          title={m.apps_stats_network()}
          value={`↓ ${bytes(metrics => metrics.networkRx)}`}
          detail={`↑ ${bytes(metrics => metrics.networkTx)}`}
          icon={NetworkIcon}
        />
        <StatCard
          title={m.apps_stats_disk()}
          value={`↓ ${bytes(metrics => metrics.blockRead)}`}
          detail={`↑ ${bytes(metrics => metrics.blockWrite)}`}
          icon={HardDriveIcon}
        />
      </div>
      {detail ? (
        <FadeIn>
          <div className="flex flex-col gap-4">
            {detail.services.map(service => (
              <ServiceCard key={service.name} project={detail.summary.name} service={service} stats={stats} />
            ))}
          </div>
        </FadeIn>
      ) : (
        // About the height of a service with one container: the list it stands for grows below it, and moves nothing.
        <Pending className="h-48 w-full" label={m.apps_detail_reading()} page />
      )}
    </>
  );
}

/**
 * What the memory card says the containers may take, a dash until a frame and the host have said it: written always,
 * so that the card keeps its height as it comes.
 */
function memoryDetail(available: AvailableMemory | null): string {
  if (available === null) {
    return missingValue;
  }

  const bytes = formatSize(available.bytes);

  return available.isHost ? m.apps_stats_on_the_host({ bytes }) : m.apps_stats_available({ bytes });
}

type AppHeaderProps = {
  /** The app's name, from the URL, shown before it is read. */
  project: string;
  /** The app once read: its icon, how it runs, and what it is made of. */
  summary: ProjectSummary | undefined;
};

/**
 * The head of an app's page: its name at once, then its icon, how it runs and what it is made of once read, in places
 * kept meanwhile, so that nothing moves as they come but for an app with no icon, whose name takes its place.
 */
function AppHeader({ project, summary }: AppHeaderProps) {
  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-2">
        {summary === undefined && <span aria-hidden="true" className="size-7" />}
        {summary?.icon && <img src={summary.icon} alt="" className="size-7 object-contain" />}
        <h1 className="text-2xl font-semibold">{project}</h1>
        <DisconnectedMark shown={dockerShown.projects} />
        {summary && (
          <FadeIn>
            <Badge variant={statusBadgeVariant(summary.status)}>{appsLabels.status[summary.status]()}</Badge>
            {summary.updateAvailable && <Badge variant="outline">{m.apps_detail_update_available()}</Badge>}
          </FadeIn>
        )}
      </div>
      <p className="min-h-5 text-sm text-muted-foreground">
        {summary && (
          <>
            {m.apps_detail_services({ count: summary.serviceCount })} ·{" "}
            {m.apps_detail_containers_running({ running: summary.runningCount, total: summary.containerIds.length })}
          </>
        )}
      </p>
    </div>
  );
}

/** What an app that is not installed shows. */
function AppNotFound({ project }: { project: string }) {
  return (
    <Empty>
      <EmptyHeader>
        <EmptyMedia variant="icon">
          <BoxIcon />
        </EmptyMedia>
        <EmptyTitle>{m.apps_detail_not_found()}</EmptyTitle>
        <EmptyDescription>{m.apps_detail_not_found_description({ project })}</EmptyDescription>
      </EmptyHeader>
      <EmptyContent>
        <Button render={<Link to="/apps">{m.apps_detail_back_to_apps()}</Link>} />
      </EmptyContent>
    </Empty>
  );
}

type AppReadFailureProps = {
  project: string;
  /** Why the app's read failed. */
  error: Error;
  isRefetching: boolean;
  retry: () => void;
};

/** Why the app could not be read: not installed, or why the server said, with a Retry. */
function AppReadFailure({ project, error, isRefetching, retry }: AppReadFailureProps) {
  if (isUnknownProject(error)) {
    return <AppNotFound project={project} />;
  }

  return (
    <Alert variant="destructive">
      <AlertTitle>{m.apps_detail_read_failed()}</AlertTitle>
      <AlertDescription>{describeError(error)}</AlertDescription>
      <AlertAction>
        <Button type="button" variant="outline" size="sm" disabled={isRefetching} onClick={retry}>
          {m.common_actions_retry()}
        </Button>
      </AlertAction>
    </Alert>
  );
}

/**
 * `/apps/:project`: an installed app as Docker runs it, its services and containers, read again when the server says
 * the daemon changed them, their usage live, its compose commands, the badge of an update the last image check found,
 * its backups, which show whatever Docker answers, and the link to its editor, the app's folder in the store.
 */
function AppDetailPage() {
  const { project } = useParams({ from: "/_app/apps/$project" });

  // Keyed: another app's page starts over, its commands' state and panel included.
  return <AppDetail key={project} project={project} />;
}

/**
 * The page of `project`: its header, its actions and its usage at once, which the app's read and the stats fill in,
 * and its services once read. Its commands' dialogs and panel stay while a read again fails.
 */
function AppDetail({ project }: { project: string }) {
  const { data, error, refetch, isRefetching } = useQuery(dockerQueries.project(project));
  // No command, nor its editor, on an app that may not be installed: the buttons show disabled until it is read.
  const compose = useComposeCommand(data ? [project] : []);

  return (
    <main>
      <title>{m.apps_detail_document_title({ project })}</title>
      <Button variant="link" className="w-fit px-0" render={<Link to="/apps">{m.apps_detail_all_apps()}</Link>} />
      {/* A read again that failed shows why alone, not the app as it was. */}
      {error ? (
        <FadeIn>
          <AppReadFailure project={project} error={error} isRefetching={isRefetching} retry={() => void refetch()} />
        </FadeIn>
      ) : (
        <>
          <AppHeader project={project} summary={data?.summary} />
          <ProjectActions compose={compose} project={project}>
            {/* A link, not a button: a middle click opens the editor in a new tab. */}
            {data ? (
              <Link to="/store/$id/edit" params={{ id: project }} className={buttonVariants({ variant: "outline" })}>
                <PencilIcon data-icon="inline-start" />
                {m.apps_detail_edit()}
              </Link>
            ) : (
              <Button type="button" variant="outline" disabled>
                <PencilIcon data-icon="inline-start" />
                {m.apps_detail_edit()}
              </Button>
            )}
          </ProjectActions>
          <AppLiveStats detail={data} />
        </>
      )}
      <BackupsCard project={project} />
      <ComposeDialogs compose={compose} subject={project} count={1} />
    </main>
  );
}
