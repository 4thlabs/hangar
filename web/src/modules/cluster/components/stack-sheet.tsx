import { useMutation, useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { PencilIcon, RefreshCwIcon, RocketIcon, Trash2Icon, UploadIcon } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { StackTask, SwarmStack } from "#libs/api";
import { relativeTime } from "#libs/format";
import { clusterMutations, clusterQueries } from "#modules/cluster/api/cluster-queries.ts";
import { ServiceLogsSheet } from "#modules/cluster/components/service-logs-sheet.tsx";
import { isDeployed } from "#modules/cluster/helpers/cluster-stacks.ts";
import { useStackDeploy } from "#modules/cluster/hooks/use-stack-deploy.ts";
import { ConfirmDialog } from "#modules/common/components/confirm-dialog.tsx";
import { PendingButton } from "#modules/common/components/pending-button.tsx";
import { Pending } from "#modules/common/components/pending.tsx";
import { QueryRegion } from "#modules/common/components/region.tsx";
import { toastFailure, toastSuccess } from "#modules/common/components/toast.ts";
import { commonLabels } from "#modules/common/helpers/common-labels.ts";
import { describeErrorDetail } from "#modules/common/helpers/error-message.ts";
import { useNow } from "#modules/common/hooks/use-now.ts";
import { Badge } from "#modules/common/ui/badge.tsx";
import { Button, buttonVariants } from "#modules/common/ui/button.tsx";
import { Sheet, SheetContent, SheetDescription, SheetHeader, SheetTitle } from "#modules/common/ui/sheet.tsx";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "#modules/common/ui/table.tsx";
import { m } from "#paraglide/messages.js";

type StackSheetProps = {
  /** The stack to show, `null` keeping the sheet closed. */
  stack: SwarmStack | null;
  onClose: () => void;
};

/**
 * A stack: its tasks per node, with the past attempts, its services' logs, and, for an installed app that can run in
 * the swarm, its deploy, with its output as it comes, and its removal.
 */
export function StackSheet({ stack, onClose }: StackSheetProps) {
  const deploy = useStackDeploy();
  const remove = useMutation(clusterMutations.remove());
  const [confirmingRemoval, setConfirmingRemoval] = useState(false);
  const name = stack?.name ?? "";
  const deployed = stack !== null && isDeployed(stack);
  const manageable = stack?.manageable ?? false;
  const deployLabel = deployed ? m.cluster_sheet_update() : m.cluster_sheet_deploy();
  const DeployIcon = deployed ? UploadIcon : RocketIcon;

  // The deploy shown is the open stack's alone: closing the sheet stops reading its output, and the deploy goes on.
  const close = () => {
    deploy.close();
    onClose();
  };

  const confirmRemoval = () => {
    setConfirmingRemoval(false);
    remove.mutate(
      { stack: name },
      {
        onSuccess: () => {
          toastSuccess(m.cluster_sheet_removed(), m.cluster_sheet_removed_description({ stack: name }));
          close();
        },
        onError: error => toastFailure(m.cluster_sheet_remove_failed(), error),
      },
    );
  };

  return (
    <Sheet open={stack !== null} onOpenChange={open => !open && close()}>
      {/* The full screen on a phone, for the task table. The `data-[side=right]` prefix is the sheet's own. */}
      <SheetContent className="data-[side=right]:w-full data-[side=right]:sm:max-w-3xl">
        <SheetHeader>
          <SheetTitle>{name}</SheetTitle>
          <SheetDescription>
            {deployed ? m.cluster_sheet_deployed_description() : m.cluster_sheet_undeployed_description()}
          </SheetDescription>
        </SheetHeader>
        <div className="flex flex-col gap-4 overflow-y-auto px-4 pb-4">
          {manageable && (
            <div className="flex flex-wrap gap-2">
              <PendingButton
                type="button"
                size="sm"
                pending={deploy.isRunning}
                disabled={remove.isPending}
                pendingLabel={deployLabel}
                icon={<DeployIcon data-icon="inline-start" />}
                title="docker stack deploy"
                onClick={() => deploy.start(name)}
              >
                {deployLabel}
              </PendingButton>
              <Link
                to="/store/$id/edit"
                params={{ id: name }}
                className={buttonVariants({ variant: "outline", size: "sm" })}
              >
                <PencilIcon data-icon="inline-start" />
                {m.cluster_sheet_edit()}
              </Link>
              {deployed && (
                <Button
                  type="button"
                  size="sm"
                  variant="destructive"
                  disabled={remove.isPending || deploy.isRunning}
                  title="docker stack rm"
                  onClick={() => setConfirmingRemoval(true)}
                >
                  <Trash2Icon data-icon="inline-start" />
                  {m.cluster_sheet_remove()}
                </Button>
              )}
            </div>
          )}
          {!deployed && deploy.stack !== name && (
            <p className="text-sm text-muted-foreground">{m.cluster_sheet_not_deployed()}</p>
          )}
          {deploy.stack === name && <DeployOutputSection deploy={deploy} />}
          {/* Keyed: another stack's tasks are another view, which mounts and fades in on its own. */}
          {deployed && <StackTasks key={name} stack={name} />}
        </div>
      </SheetContent>
      <ConfirmDialog
        open={confirmingRemoval}
        title={m.cluster_sheet_confirm_remove_title({ stack: name })}
        description={m.cluster_sheet_confirm_remove_description()}
        confirmLabel={m.cluster_sheet_remove()}
        destructive
        onConfirm={confirmRemoval}
        onCancel={() => setConfirmingRemoval(false)}
      />
    </Sheet>
  );
}

/** The output of the deploy, kept at its tail as it comes, and how it ended. */
function DeployOutputSection({ deploy }: { deploy: ReturnType<typeof useStackDeploy> }) {
  const { output, status, error } = deploy;
  const viewport = useRef<HTMLPreElement>(null);
  const endError = output.end?.error ?? null;

  useEffect(() => {
    if (viewport.current) {
      viewport.current.scrollTop = viewport.current.scrollHeight;
    }
  }, [output.lines]);

  return (
    <section className="flex flex-col gap-2" aria-label={m.cluster_deploy_title()}>
      <div className="flex flex-wrap items-center gap-2">
        <h3 className="text-sm font-medium">{m.cluster_deploy_title()}</h3>
        {output.end === null ? (
          <Badge variant={status === "error" ? "destructive" : "secondary"}>{commonLabels.logStatus[status]()}</Badge>
        ) : (
          <Badge variant={endError === null ? "default" : "destructive"}>
            {endError === null ? m.cluster_deploy_succeeded() : m.cluster_deploy_failed()}
          </Badge>
        )}
      </div>
      <p className="text-xs text-muted-foreground">{m.cluster_deploy_hint()}</p>
      {output.commandLine !== null && <p className="font-mono text-xs">{output.commandLine}</p>}
      {error && <p className="text-sm text-destructive">{error}</p>}
      {endError !== null && <p className="text-sm text-destructive">{describeErrorDetail(endError)}</p>}
      <pre ref={viewport} className="h-72 overflow-auto rounded-lg bg-muted p-3 font-mono text-xs whitespace-pre-wrap">
        {output.lines.length > 0 ? output.lines.join("\n") : m.cluster_deploy_starting()}
      </pre>
    </section>
  );
}

/** The tasks of a deployed stack, read as the sheet opens, and its services' logs. */
function StackTasks({ stack }: { stack: string }) {
  const tasks = useQuery(clusterQueries.tasks(stack));

  return (
    <>
      <PendingButton
        type="button"
        size="sm"
        variant="outline"
        className="self-start"
        pending={tasks.isFetching}
        pendingLabel={m.cluster_sheet_refresh()}
        icon={<RefreshCwIcon data-icon="inline-start" />}
        onClick={() => void tasks.refetch()}
      >
        {m.cluster_sheet_refresh()}
      </PendingButton>
      <QueryRegion
        query={tasks}
        failure={m.cluster_sheet_tasks_read_failed()}
        fallback={<Pending className="h-32 w-full" label={m.cluster_sheet_tasks_reading()} />}
      >
        {read => (
          <>
            <ServiceLogs stack={stack} tasks={read} />
            <TaskTable tasks={read} />
          </>
        )}
      </QueryRegion>
    </>
  );
}

/** A logs button per service of the stack, each following every task of it, on every node. */
function ServiceLogs({ stack, tasks }: { stack: string; tasks: readonly StackTask[] }) {
  const services = [...new Set(tasks.map(task => task.service))].sort();

  if (services.length === 0) {
    return null;
  }

  return (
    <div className="flex flex-wrap items-center gap-2">
      <span className="text-sm text-muted-foreground">{m.cluster_sheet_logs()}</span>
      {services.map(service => (
        <ServiceLogsSheet key={service} stack={stack} service={service} />
      ))}
    </div>
  );
}

/** A row per task, a failed one with Docker's reason. */
function TaskTable({ tasks }: { tasks: readonly StackTask[] }) {
  const now = useNow();

  if (tasks.length === 0) {
    return <p className="text-sm text-muted-foreground">{m.cluster_sheet_no_tasks()}</p>;
  }

  return (
    <Table>
      <TableHeader>
        <TableRow>
          <TableHead>{m.cluster_sheet_task()}</TableHead>
          <TableHead>{m.cluster_sheet_node()}</TableHead>
          <TableHead>{m.cluster_sheet_state()}</TableHead>
          <TableHead>{m.cluster_sheet_error()}</TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        {tasks.map(task => (
          <TableRow key={task.id}>
            <TableCell className="font-medium">{task.name}</TableCell>
            <TableCell>{task.node}</TableCell>
            <TableCell>
              {task.since
                ? m.cluster_sheet_state_since({ state: task.state, since: relativeTime(Date.parse(task.since), now) })
                : task.state}
            </TableCell>
            <TableCell className="max-w-64 whitespace-normal text-destructive">{task.error}</TableCell>
          </TableRow>
        ))}
      </TableBody>
    </Table>
  );
}
