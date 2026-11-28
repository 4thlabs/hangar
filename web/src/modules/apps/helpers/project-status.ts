import type { ProjectContainer, ProjectStatus } from "#libs/api";
import { appsLabels } from "#modules/apps/helpers/apps-labels.ts";

// How the page shows how an app, a service or a container runs.

/** The badge of a status: destructive when unhealthy, outlined when partial. */
export function statusBadgeVariant(status: ProjectStatus) {
  if (status === "unhealthy") {
    return "destructive" as const;
  }

  if (status === "partial") {
    return "outline" as const;
  }

  return "secondary" as const;
}

/** What a container's badge says: its healthcheck when it has one, its state otherwise. */
export function containerStatusLabel(container: ProjectContainer): string {
  return container.health ? appsLabels.health[container.health]() : appsLabels.containerState[container.state]();
}

/** Whether a container's badge is destructive: an unhealthy or dead container. */
export function isContainerFailing(container: ProjectContainer): boolean {
  return container.health === "unhealthy" || container.state === "dead";
}

/** The dot before a service, filled by how it runs, as the Waku version draws it. */
export const statusDotClasses = {
  running: "bg-emerald-500",
  partial: "bg-amber-500",
  stopped: "bg-muted-foreground/60",
  unhealthy: "bg-destructive",
} satisfies Record<ProjectStatus, string>;
