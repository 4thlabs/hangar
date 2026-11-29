import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import type { DockerOverview, ProjectSummary } from "#libs/api";
import { dockerQueries } from "#modules/common/api/docker-queries.ts";
import { QueryRegion } from "#modules/common/components/region.tsx";
import { useDockerChanges } from "#modules/common/hooks/use-docker-changes.ts";
import { keptUntilReload } from "#modules/widgets/api/widgets-queries.ts";
import { WidgetFailure, WidgetSkeleton } from "#modules/widgets/components/widget-states.tsx";
import {
  WidgetCard,
  WidgetContent,
  WidgetFooter,
  WidgetHeader,
  WidgetMetadata,
} from "#modules/widgets/components/widget.tsx";
import { defineWidget } from "#modules/widgets/define-widget.ts";
import { WidgetIcon, widgetLook } from "#modules/widgets/helpers/widget-appearance.ts";
import { m } from "#paraglide/messages.js";
import { HostMetrics } from "./host-metrics.tsx";

/** `docker-general-stats`: the usage of the Docker host, read from the Docker routes. */
export const dockerWidget = defineWidget("docker-general-stats", {
  icon: WidgetIcon.dashboard("docker"),
  className: "@container min-h-64",
  title: m.widgets_docker_general_stats_title,
  errorDescription: m.widgets_docker_general_stats_error_description,
  card: DockerCard,
});

/**
 * The containers, images and volumes of the Docker host Hangar runs on, and the installed apps the image check found
 * behind their registry, from the Docker routes, in its own region: the card follows the daemon's changes, and reads
 * them again as they change. The card never asks a registry itself.
 */
export function DockerCard() {
  const look = widgetLook(dockerWidget);
  // Read together, above the region: the updates show once read, and none while they are not. Kept until the page is
  // reloaded, as every read of the dashboard; given here, not in `dockerQueries`, which the apps' pages read too.
  const overview = useQuery({ ...dockerQueries.overview(), gcTime: keptUntilReload });
  const { data: projects } = useQuery({ ...dockerQueries.projects(), gcTime: keptUntilReload });

  // Followed while the host is read too, or failed: a change meanwhile reads it again.
  useDockerChanges();

  return (
    <QueryRegion
      query={overview}
      fallback={<WidgetSkeleton look={look} />}
      failure={failure => <WidgetFailure look={look} {...failure} />}
    >
      {host => <DockerHost overview={host} projects={projects ?? []} />}
    </QueryRegion>
  );
}

type DockerHostProps = {
  overview: DockerOverview;
  projects: readonly ProjectSummary[];
};

/** The card, once the host is read, and the installed apps the image check found an update for. */
function DockerHost({ overview, projects }: DockerHostProps) {
  const look = widgetLook(dockerWidget);

  const outdated = projects
    .filter(project => project.updateAvailable)
    .map(project => project.name)
    .sort();

  return (
    <WidgetCard className={look.className}>
      <WidgetHeader
        icon={look.icon}
        title={look.title}
        description={
          <WidgetMetadata>
            <span>{m.widgets_docker_version({ version: overview.version })}</span>
            <span>{m.widgets_counts_containers({ count: overview.containers.total })}</span>
          </WidgetMetadata>
        }
      />

      <WidgetContent>
        <HostMetrics containers={overview.containers} images={overview.images} volumes={overview.volumes} />
      </WidgetContent>

      {outdated.length > 0 && (
        <WidgetFooter title={m.widgets_docker_updates_available()}>
          <ul className="flex flex-wrap gap-x-4 gap-y-1 text-sm">
            {outdated.map(project => (
              <li key={project}>
                <Link to="/apps/$project" params={{ project }} className="font-medium text-chart-4 hover:underline">
                  {project}
                </Link>
              </li>
            ))}
          </ul>
        </WidgetFooter>
      )}
    </WidgetCard>
  );
}
