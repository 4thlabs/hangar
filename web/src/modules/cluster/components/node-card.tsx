import type { SwarmCluster, SwarmNode } from "#libs/api";
import { bytes } from "#libs/format";
import { NodeActions } from "#modules/cluster/components/node-actions.tsx";
import { NodeLabelBadge } from "#modules/cluster/components/node-label-badge.tsx";
import { NodeLabelsDialog } from "#modules/cluster/components/node-labels-dialog.tsx";
import { clusterLabels } from "#modules/cluster/helpers/cluster-labels.ts";
import {
  availabilityVariant,
  isOutsideRaft,
  roleLabel,
  roleVariant,
  sortedLabels,
  statusVariant,
} from "#modules/cluster/helpers/node-badge.ts";
import { Badge } from "#modules/common/ui/badge.tsx";
import { Card, CardDescription, CardFooter, CardHeader, CardTitle } from "#modules/common/ui/card.tsx";
import { m } from "#paraglide/messages.js";

type NodeCardProps = {
  cluster: SwarmCluster;
  node: SwarmNode;
};

/** A node of the swarm: what it is, how busy, and what can be changed on it. Its stacks are in the table below. */
export function NodeCard({ cluster, node }: NodeCardProps) {
  const labels = sortedLabels(node.labels);
  const engineLabels = sortedLabels(node.engineLabels);

  return (
    // A region named after the node, which a screen reader lists among the page's.
    <Card role="region" aria-label={node.hostname}>
      <CardHeader>
        <CardTitle className="flex flex-wrap items-center gap-2">
          {node.hostname}
          {node.id === cluster.currentNodeId && (
            <span className="text-xs font-normal text-muted-foreground">{m.cluster_node_current()}</span>
          )}
        </CardTitle>
        <div className="flex flex-wrap gap-1.5">
          <Badge
            variant={roleVariant(node)}
            title={isOutsideRaft(node) ? m.cluster_role_outside_raft_hint() : undefined}
          >
            {roleLabel(node)}
          </Badge>
          <Badge variant={statusVariant(node.status)}>{clusterLabels.status[node.status]()}</Badge>
          <Badge variant={availabilityVariant(node.availability)}>
            {clusterLabels.availability[node.availability]()}
          </Badge>
        </div>
        <CardDescription>
          {m.cluster_node_resources({ cpus: node.cpus, memory: bytes(node.memoryBytes), version: node.engineVersion })}
        </CardDescription>
        <CardDescription>{m.cluster_node_tasks({ count: node.tasks })}</CardDescription>
        {labels.length + engineLabels.length > 0 && (
          <ul className="flex flex-wrap gap-1.5" aria-label={m.cluster_node_labels()}>
            {labels.map(([key, value]) => (
              <li key={key} className="max-w-full">
                <NodeLabelBadge name={key} value={value} source="node" />
              </li>
            ))}
            {engineLabels.map(([key, value]) => (
              <li key={`engine.${key}`} className="max-w-full">
                <NodeLabelBadge name={key} value={value} source="engine" />
              </li>
            ))}
          </ul>
        )}
      </CardHeader>
      <CardFooter className="mt-auto flex-wrap gap-2">
        <NodeLabelsDialog node={node} />
        {node.actions.length > 0 && <NodeActions cluster={cluster} node={node} />}
      </CardFooter>
    </Card>
  );
}
