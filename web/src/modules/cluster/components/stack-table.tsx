import type { SwarmStack } from "#libs/api";
import { missingValue } from "#libs/format";
import { clusterLabels } from "#modules/cluster/helpers/cluster-labels.ts";
import type { StackSortColumn, StacksSort } from "#modules/cluster/helpers/cluster-search.ts";
import { isDeployed } from "#modules/cluster/helpers/cluster-stacks.ts";
import { healthClasses, healthSymbols } from "#modules/cluster/helpers/cluster-view.ts";
import { SortableHead } from "#modules/common/components/sortable-head.tsx";
import { Badge } from "#modules/common/ui/badge.tsx";
import { Table, TableBody, TableCell, TableHeader, TableRow } from "#modules/common/ui/table.tsx";
import { m } from "#paraglide/messages.js";

type StackTableProps = {
  stacks: readonly SwarmStack[];
  sort: StacksSort;
  onSort: (column: StackSortColumn) => void;
  onOpen: (stack: string) => void;
};

/**
 * The stacks of the swarm, a row each: its health, its replicas and the nodes its tasks run on. A stack running nowhere
 * stays listed, so that its sheet still tells why, and so does an installed app not deployed yet, whose sheet deploys
 * it. Its name opens the sheet.
 */
export function StackTable({ stacks, sort, onSort, onOpen }: StackTableProps) {
  return (
    <Table>
      <TableHeader>
        <TableRow>
          <SortableHead column="name" label={m.cluster_table_stack()} sort={sort} onSort={onSort} />
          <SortableHead column="health" label={m.cluster_table_health()} sort={sort} onSort={onSort} />
          <SortableHead column="replicas" label={m.cluster_table_replicas()} sort={sort} onSort={onSort} />
          <SortableHead column="nodes" label={m.cluster_table_nodes()} sort={sort} onSort={onSort} />
        </TableRow>
      </TableHeader>
      <TableBody>
        {stacks.map(stack => (
          <TableRow key={stack.name}>
            <TableCell className="font-medium">
              <div className="flex flex-wrap items-center gap-2">
                <button
                  type="button"
                  className="cursor-pointer hover:underline"
                  aria-label={m.cluster_table_open({ stack: stack.name })}
                  onClick={() => onOpen(stack.name)}
                >
                  {stack.name}
                </button>
                {stack.manageable && <Badge variant="outline">{m.cluster_origin_hangar()}</Badge>}
              </div>
            </TableCell>
            <TableCell>
              <span className="flex items-center gap-2">
                <span className={healthClasses[stack.health]} aria-hidden>
                  {healthSymbols[stack.health]}
                </span>
                {clusterLabels.health[stack.health]()}
              </span>
            </TableCell>
            <TableCell className="tabular-nums">
              {isDeployed(stack) ? `${stack.running}/${stack.desired}` : missingValue}
            </TableCell>
            <TableCell>
              <Placement stack={stack} />
            </TableCell>
          </TableRow>
        ))}
      </TableBody>
    </Table>
  );
}

/** The nodes a stack's tasks run on, or why there are none. */
function Placement({ stack }: { stack: SwarmStack }) {
  if (!isDeployed(stack)) {
    return <span className="text-muted-foreground">{missingValue}</span>;
  }

  if (stack.placement.length === 0) {
    return <span className="text-muted-foreground">{m.cluster_table_no_tasks()}</span>;
  }

  return (
    <div className="flex flex-wrap gap-1.5">
      {stack.placement.map(place => (
        <Badge key={place.nodeId} variant="secondary">
          {place.hostname} · {place.tasks}
        </Badge>
      ))}
    </div>
  );
}
