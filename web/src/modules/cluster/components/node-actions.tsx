import { useMutation } from "@tanstack/react-query";
import { useState } from "react";
import type { NodeAction, SwarmCluster, SwarmNode } from "#libs/api";
import { clusterMutations } from "#modules/cluster/api/cluster-queries.ts";
import { clusterLabels } from "#modules/cluster/helpers/cluster-labels.ts";
import { nodeConfirmation } from "#modules/cluster/helpers/node-confirmation.ts";
import { ConfirmDialog } from "#modules/common/components/confirm-dialog.tsx";
import { PendingButton } from "#modules/common/components/pending-button.tsx";
import { toastFailure, toastSuccess } from "#modules/common/components/toast.ts";
import { m } from "#paraglide/messages.js";

type NodeActionsProps = {
  cluster: SwarmCluster;
  node: SwarmNode;
};

/** The actions that apply to a node, as the server lists them, each behind a confirmation that says what it costs. */
export function NodeActions({ cluster, node }: NodeActionsProps) {
  const [confirming, setConfirming] = useState<NodeAction | null>(null);
  const change = useMutation(clusterMutations.changeNode());
  const running = change.isPending ? change.variables.data.action : null;
  const confirmation = confirming === null ? null : nodeConfirmation(cluster, node, confirming);

  const confirm = (action: NodeAction) => {
    setConfirming(null);
    change.mutate(
      { node: node.id, data: { action } },
      {
        onSuccess: () =>
          toastSuccess(clusterLabels.action[action](), clusterLabels.done[action]({ hostname: node.hostname })),
        onError: error => toastFailure(m.cluster_actions_failed({ action: clusterLabels.action[action]() }), error),
      },
    );
  };

  return (
    <>
      <div className="flex flex-wrap gap-2">
        {node.actions.map(action => (
          <PendingButton
            key={action}
            type="button"
            size="sm"
            variant={action === "remove" ? "destructive" : "outline"}
            pending={running === action}
            pendingLabel={clusterLabels.action[action]()}
            disabled={change.isPending}
            onClick={() => setConfirming(action)}
          >
            {clusterLabels.action[action]()}
          </PendingButton>
        ))}
      </div>
      <ConfirmDialog
        open={confirmation !== null}
        title={confirmation?.title ?? ""}
        description={confirmation?.sentences.map(sentence => (
          <span key={sentence} className="block">
            {sentence}
          </span>
        ))}
        destructive={confirmation?.destructive ?? false}
        onConfirm={() => confirming !== null && confirm(confirming)}
        onCancel={() => setConfirming(null)}
      />
    </>
  );
}
