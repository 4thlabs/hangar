import { useQuery } from "@tanstack/react-query";
import { createFileRoute, useNavigate, useSearch } from "@tanstack/react-router";
import { RefreshCwIcon } from "lucide-react";
import { useState } from "react";
import { clusterQueries } from "#modules/cluster/api/cluster-queries.ts";
import { ClusterEmpty } from "#modules/cluster/components/cluster-empty.tsx";
import { NodeCard } from "#modules/cluster/components/node-card.tsx";
import { StackFilterMenus } from "#modules/cluster/components/stack-filter-menus.tsx";
import { StackSheet } from "#modules/cluster/components/stack-sheet.tsx";
import { StackTable } from "#modules/cluster/components/stack-table.tsx";
import { SwarmSetup } from "#modules/cluster/components/swarm-setup.tsx";
import { TokensDialog } from "#modules/cluster/components/tokens-dialog.tsx";
import { validateClusterSearch, type StackSortColumn } from "#modules/cluster/helpers/cluster-search.ts";
import { clusterView } from "#modules/cluster/helpers/cluster-view.ts";
import { pageRead } from "#modules/common/api/page-read.ts";
import { DisconnectedMark } from "#modules/common/components/disconnected-mark.tsx";
import { PendingButton } from "#modules/common/components/pending-button.tsx";
import { FadeIn, Pending } from "#modules/common/components/pending.tsx";
import { describeError } from "#modules/common/helpers/error-message.ts";
import { nextSort, serializeSort } from "#modules/common/helpers/table-sort.ts";
import { Alert, AlertAction, AlertDescription, AlertTitle } from "#modules/common/ui/alert.tsx";
import { Button } from "#modules/common/ui/button.tsx";
import { m } from "#paraglide/messages.js";

/** `/cluster`, the swarm of the server's node, its stacks filtered by its search. */
export const Route = createFileRoute("/_app/cluster/")({
  validateSearch: validateClusterSearch,
  staticData: { searchable: true },
  // Awaited (ADR 0002, rule 15, as #356 amended it): the page it leaves stays until the swarm is read.
  loader: async ({ context }) => {
    await pageRead(context.queryClient, clusterQueries.view());
  },
  component: ClusterPage,
});

/**
 * `/cluster`: the swarm's nodes and stacks on a manager, what a node that cannot describe it knows otherwise, and the
 * forms that create or join one on a node in none. Read again as the page's follow stream says the swarm changed, with
 * the disconnected mark while the server's reloads of it fail, and after the page's own changes.
 */
function ClusterPage() {
  const search = useSearch({ from: "/_app/cluster/" });
  const navigate = useNavigate({ from: "/cluster/" });
  const { data, error, isPending, refetch, isRefetching } = useQuery(clusterQueries.view());
  const [openStack, setOpenStack] = useState<string | null>(null);

  const view = data ? clusterView(data, search, openStack) : null;
  const cluster = view?.cluster ?? null;

  const onSort = (column: StackSortColumn) => {
    const sort = nextSort(view?.sort ?? null, column);

    void navigate({
      search: previous => ({ ...previous, sort: sort ? serializeSort(sort) : undefined }),
      replace: true,
    });
  };

  return (
    <main className="flex flex-col gap-6">
      <title>{m.cluster_page_document_title()}</title>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <div className="flex flex-wrap items-center gap-2">
            <h1 className="text-2xl font-semibold">{m.cluster_page_title()}</h1>
            <DisconnectedMark shown={[{ kind: "swarm" }]} />
          </div>
          <p className="text-sm text-muted-foreground">
            {cluster ? (
              <>
                {view?.shortId} · {m.cluster_summary_nodes({ count: cluster.nodes.length })} ·{" "}
                {m.cluster_summary_managers({ count: cluster.managers })} (
                {m.cluster_summary_tolerance({ count: cluster.faultTolerance })})
              </>
            ) : (
              m.cluster_page_description()
            )}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          {cluster && <TokensDialog />}
          <PendingButton
            type="button"
            variant="outline"
            pending={isRefetching}
            pendingLabel={m.cluster_page_refresh()}
            icon={<RefreshCwIcon data-icon="inline-start" />}
            onClick={() => void refetch()}
          >
            {m.cluster_page_refresh()}
          </PendingButton>
        </div>
      </div>
      <FadeIn>
        {error && (
          <Alert variant="destructive">
            <AlertTitle>{m.cluster_page_unavailable()}</AlertTitle>
            <AlertDescription>{describeError(error)}</AlertDescription>
            <AlertAction>
              <Button type="button" variant="outline" size="sm" disabled={isRefetching} onClick={() => void refetch()}>
                {m.common_actions_retry()}
              </Button>
            </AlertAction>
          </Alert>
        )}
        {cluster && view && (
          <>
            <div className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3">
              {cluster.nodes.map(node => (
                <NodeCard key={node.id} cluster={cluster} node={node} />
              ))}
            </div>
            <section className="flex flex-col gap-3" aria-label={m.cluster_stacks_title()}>
              <div className="flex flex-wrap items-center justify-between gap-3">
                <h2 className="text-lg font-semibold">{m.cluster_stacks_title()}</h2>
                <div className="flex flex-wrap items-center gap-2">
                  <StackFilterMenus stacks={cluster.stacks} nodes={cluster.nodes} />
                </div>
              </div>
              {view.visible.length > 0 ? (
                <StackTable stacks={view.visible} sort={view.sort} onSort={onSort} onOpen={setOpenStack} />
              ) : (
                <p className="text-sm text-muted-foreground">
                  {cluster.stacks.length === 0 ? m.cluster_stacks_empty() : m.cluster_stacks_no_match()}
                </p>
              )}
            </section>
          </>
        )}
        {view?.empty && <ClusterEmpty empty={view.empty} />}
        {view?.canSetUp && <SwarmSetup />}
      </FadeIn>
      {isPending && <Pending className="h-40 w-full" label={m.cluster_page_reading()} />}
      <StackSheet stack={view?.open ?? null} onClose={() => setOpenStack(null)} />
    </main>
  );
}
