import { useMutation, useQuery } from "@tanstack/react-query";
import { CopyIcon, KeyRoundIcon, RefreshCwIcon } from "lucide-react";
import { useState } from "react";
import { JoinRole, type JoinCommands } from "#libs/api";
import { clusterMutations, clusterQueries } from "#modules/cluster/api/cluster-queries.ts";
import { clusterLabels } from "#modules/cluster/helpers/cluster-labels.ts";
import { Pending } from "#modules/common/components/pending.tsx";
import { QueryRegion } from "#modules/common/components/region.tsx";
import { toastFailure, toastSuccess } from "#modules/common/components/toast.ts";
import { Button } from "#modules/common/ui/button.tsx";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "#modules/common/ui/dialog.tsx";
import { toast } from "#modules/common/ui/toast.tsx";
import { m } from "#paraglide/messages.js";

/** The roles, in the order the dialog lists their commands. */
const joinRoles: readonly JoinRole[] = [JoinRole.worker, JoinRole.manager];

/**
 * The join commands, behind a click: they carry the tokens, so they are read only when asked for, and forgotten when
 * the dialog closes.
 */
export function TokensDialog() {
  const [revealed, setRevealed] = useState(false);

  return (
    <Dialog onOpenChange={open => !open && setRevealed(false)}>
      <DialogTrigger render={<Button type="button" variant="outline" />}>
        <KeyRoundIcon data-icon="inline-start" />
        {m.cluster_tokens_trigger()}
      </DialogTrigger>
      <DialogContent className="sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>{m.cluster_tokens_title()}</DialogTitle>
          <DialogDescription>{m.cluster_tokens_description()}</DialogDescription>
        </DialogHeader>
        {revealed ? (
          <JoinCommandsRead />
        ) : (
          <Button type="button" className="self-start" onClick={() => setRevealed(true)}>
            <KeyRoundIcon data-icon="inline-start" />
            {m.cluster_tokens_reveal()}
          </Button>
        )}
      </DialogContent>
    </Dialog>
  );
}

/** The commands, read as it mounts, and dropped from the cache as it goes. */
function JoinCommandsRead() {
  const commands = useQuery(clusterQueries.joinCommands());

  return (
    <QueryRegion
      query={commands}
      failure={m.cluster_tokens_read_failed()}
      fallback={<Pending className="h-32 w-full" label={m.cluster_tokens_reading()} />}
    >
      {read => <JoinCommandsList commands={read} isReading={commands.isFetching} />}
    </QueryRegion>
  );
}

/** A command per role, to copy, and its token to regenerate, which waits for the commands read again. */
function JoinCommandsList({ commands, isReading }: { commands: JoinCommands; isReading: boolean }) {
  const rotate = useMutation(clusterMutations.rotateToken());

  const copy = async (command: string) => {
    try {
      await navigator.clipboard.writeText(command);
      toast.add({ title: m.cluster_tokens_copied() });
    } catch {
      toast.add({
        title: m.cluster_tokens_copy_failed(),
        description: m.cluster_tokens_copy_failed_description(),
        type: "error",
      });
    }
  };

  return joinRoles.map(role => (
    <section key={role} className="flex flex-col gap-2" aria-label={clusterLabels.joinRole[role]()}>
      <h3 className="font-medium">{clusterLabels.joinRole[role]()}</h3>
      <code className="rounded-md bg-muted px-3 py-2 font-mono text-xs break-all">{commands[role]}</code>
      <div className="flex flex-wrap gap-2">
        <Button type="button" size="sm" variant="outline" onClick={() => void copy(commands[role])}>
          <CopyIcon data-icon="inline-start" />
          {m.cluster_tokens_copy()}
        </Button>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          disabled={rotate.isPending || isReading}
          onClick={() =>
            rotate.mutate(
              { role },
              {
                onSuccess: () => toastSuccess(m.cluster_tokens_rotated(), clusterLabels.rotated[role]()),
                onError: error => toastFailure(m.cluster_tokens_rotate_failed(), error),
              },
            )
          }
        >
          <RefreshCwIcon data-icon="inline-start" />
          {m.cluster_tokens_rotate()}
        </Button>
      </div>
    </section>
  ));
}
