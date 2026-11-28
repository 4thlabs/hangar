import { useNavigate, useSearch } from "@tanstack/react-router";
import type { SwarmNode, SwarmStack } from "#libs/api";
import { clusterLabels } from "#modules/cluster/helpers/cluster-labels.ts";
import {
  joinedValues,
  parseStackHealths,
  parseStackNodes,
  parseStackOrigins,
  stackHealths,
  stackOrigins,
} from "#modules/cluster/helpers/cluster-search.ts";
import { stackCounts } from "#modules/cluster/helpers/cluster-stacks.ts";
import { CheckboxFilterMenu } from "#modules/common/components/checkbox-filter-menu.tsx";
import { m } from "#paraglide/messages.js";

type StackFilterMenusProps = {
  /** Every stack, which the counts beside each checkbox are taken from. */
  stacks: readonly SwarmStack[];
  nodes: readonly SwarmNode[];
};

/** The filters of the stacks' table, ticked in the URL: who deployed it, the nodes its tasks run on, its health. */
export function StackFilterMenus({ stacks, nodes }: StackFilterMenusProps) {
  const search = useSearch({ from: "/_app/cluster/" });
  const navigate = useNavigate({ from: "/cluster/" });
  const counts = stackCounts(stacks);

  const write = (key: "health" | "node" | "origin", selected: readonly string[]) =>
    void navigate({ search: previous => ({ ...previous, [key]: joinedValues(selected) }), replace: true });

  return (
    <>
      <CheckboxFilterMenu
        label={m.cluster_filters_origin()}
        options={stackOrigins.map(origin => ({
          value: origin,
          label: clusterLabels.origin[origin](),
          count: counts.origin.get(origin) ?? 0,
        }))}
        selected={parseStackOrigins(search.origin)}
        onChange={selected => write("origin", selected)}
      />
      <CheckboxFilterMenu
        label={m.cluster_filters_node()}
        options={nodes.map(node => ({
          value: node.hostname,
          label: node.hostname,
          count: counts.node.get(node.hostname) ?? 0,
        }))}
        selected={parseStackNodes(search.node)}
        onChange={selected => write("node", selected)}
      />
      <CheckboxFilterMenu
        label={m.cluster_filters_health()}
        options={stackHealths.map(health => ({
          value: health,
          label: clusterLabels.health[health](),
          count: counts.health.get(health) ?? 0,
        }))}
        selected={parseStackHealths(search.health)}
        onChange={selected => write("health", selected)}
      />
    </>
  );
}
