import { LockIcon, NetworkIcon, ServerIcon, TriangleAlertIcon, type LucideIcon } from "lucide-react";
import type { EmptySwarm } from "#modules/cluster/helpers/cluster-labels.ts";
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "#modules/common/ui/empty.tsx";

/** The icon of each state of a node that cannot describe the cluster. */
const icons: Readonly<Record<EmptySwarm["state"], LucideIcon>> = {
  inactive: NetworkIcon,
  pending: NetworkIcon,
  locked: LockIcon,
  error: TriangleAlertIcon,
  worker: ServerIcon,
};

/** What `/cluster` shows when this node cannot describe the cluster, with the command that moves it on. */
export function ClusterEmpty({ empty }: { empty: EmptySwarm }) {
  const Icon = icons[empty.state];

  return (
    <Empty>
      <EmptyHeader>
        <EmptyMedia variant="icon">
          <Icon />
        </EmptyMedia>
        <EmptyTitle>{empty.title}</EmptyTitle>
        <EmptyDescription>{empty.description}</EmptyDescription>
      </EmptyHeader>
      {empty.command !== null && (
        <EmptyContent>
          <code className="rounded-md bg-muted px-3 py-2 font-mono text-sm">{empty.command}</code>
        </EmptyContent>
      )}
    </Empty>
  );
}
