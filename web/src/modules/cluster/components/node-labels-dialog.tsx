import { useForm } from "@tanstack/react-form";
import { useMutation } from "@tanstack/react-query";
import { PlusIcon, SaveIcon, TagIcon, Trash2Icon } from "lucide-react";
import { useRef, useState } from "react";
import type { SwarmNode } from "#libs/api";
import { clusterMutations } from "#modules/cluster/api/cluster-queries.ts";
import { NodeLabelBadge } from "#modules/cluster/components/node-label-badge.tsx";
import { sortedLabels } from "#modules/cluster/helpers/cluster-labels.ts";
import {
  changesNothing,
  exampleConstraintOf,
  labelChanges,
  labelProblem,
  labelRows,
  type NodeLabelRow,
} from "#modules/cluster/helpers/node-label-edit.ts";
import { PendingButton } from "#modules/common/components/pending-button.tsx";
import { toastSuccess } from "#modules/common/components/toast.ts";
import { errorText, formErrorsOf, submitAfterRefusal } from "#modules/common/helpers/form-errors.ts";
import { Button } from "#modules/common/ui/button.tsx";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "#modules/common/ui/dialog.tsx";
import { FieldError } from "#modules/common/ui/field.tsx";
import { Input } from "#modules/common/ui/input.tsx";
import { m } from "#paraglide/messages.js";

/**
 * The labels of a node, as lines to edit, add and drop. Nothing is sent until saved, and then only what changed. The
 * labels from the host's `daemon.json` are listed, but only the host changes them.
 */
export function NodeLabelsDialog({ node }: { node: SwarmNode }) {
  const [open, setOpen] = useState(false);

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger render={<Button type="button" variant="outline" size="sm" />}>
        <TagIcon data-icon="inline-start" />
        {m.cluster_labels_trigger()}
      </DialogTrigger>
      <DialogContent className="max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>{m.cluster_labels_title({ hostname: node.hostname })}</DialogTitle>
          <DialogDescription>
            A placement constraint reads them in <code>compose.swarm.yml</code>, for example:
          </DialogDescription>
        </DialogHeader>
        {/* Mounted with the dialog: it starts from the labels the page read, and a dialog closed unsaved leaves none. */}
        {open && <NodeLabelsForm node={node} onSaved={() => setOpen(false)} />}
      </DialogContent>
    </Dialog>
  );
}

/** The lines of the labels, and their save. */
function NodeLabelsForm({ node, onSaved }: { node: SwarmNode; onSaved: () => void }) {
  // The labels as the form opened on them: what it changes is told against them, whatever the swarm read since, so
  // that a label another operator added or changed meanwhile stands.
  const [baseline] = useState(node.labels);
  const initial = labelRows(baseline);
  const nextId = useRef(initial.length);
  const save = useMutation(clusterMutations.changeLabels());
  const engineLabels = sortedLabels(node.engineLabels);

  const form = useForm({
    defaultValues: { rows: initial },
    onSubmit: async ({ value, formApi }) => {
      try {
        await save.mutateAsync({ node: node.id, data: labelChanges(baseline, value.rows) });
        toastSuccess(m.cluster_labels_saved(), m.cluster_labels_saved_description({ hostname: node.hostname }));
        onSaved();
      } catch (failure) {
        formApi.setErrorMap({ onSubmit: formErrorsOf(failure, {}) });
      }
    },
  });

  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={event => {
        event.preventDefault();
        void submitAfterRefusal(form);
      }}
    >
      <form.Field name="rows" mode="array">
        {field => {
          const rows: NodeLabelRow[] = field.state.value;
          const problems = rows.map(row => labelProblem(row, rows));

          return (
            <div className="flex flex-col gap-3">
              <code className="rounded-md bg-muted px-3 py-2 font-mono text-xs break-all">
                constraints: [{exampleConstraintOf(rows)}]
              </code>
              {rows.length === 0 && <p className="text-sm text-muted-foreground">{m.cluster_labels_none()}</p>}
              {rows.map((row, index) => {
                const name = row.key || m.cluster_labels_this_label();

                return (
                  // On a phone the value goes under the key; from `sm` up, the line holds both.
                  <div
                    key={row.id}
                    className="grid grid-cols-[1fr_auto] items-center gap-2 sm:grid-cols-[11rem_1fr_auto]"
                  >
                    <Input
                      value={row.key}
                      placeholder={m.cluster_labels_key_placeholder()}
                      aria-label={m.cluster_labels_key()}
                      aria-invalid={problems[index] !== null}
                      className="col-start-1 row-start-1 font-mono"
                      onChange={event => field.replaceValue(index, { ...row, key: event.target.value })}
                    />
                    <Input
                      value={row.value}
                      placeholder={m.cluster_labels_value_placeholder()}
                      aria-label={m.cluster_labels_value_of({ key: name })}
                      aria-invalid={problems[index] === "invalid"}
                      className="col-start-1 row-start-2 font-mono sm:col-start-2 sm:row-start-1"
                      onChange={event => field.replaceValue(index, { ...row, value: event.target.value })}
                    />
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon"
                      aria-label={m.cluster_labels_remove({ key: name })}
                      className="col-start-2 row-span-2 row-start-1 sm:col-start-3 sm:row-span-1"
                      onClick={() => field.removeValue(index)}
                    >
                      <Trash2Icon />
                    </Button>
                  </div>
                );
              })}
              {problems.includes("invalid") && <FieldError>{m.cluster_labels_invalid()}</FieldError>}
              {problems.includes("duplicate") && <FieldError>{m.cluster_labels_duplicate()}</FieldError>}
              <Button
                type="button"
                variant="outline"
                size="sm"
                className="self-start"
                onClick={() => field.pushValue({ id: nextId.current++, key: "", value: "" })}
              >
                <PlusIcon data-icon="inline-start" />
                {m.cluster_labels_add()}
              </Button>
            </div>
          );
        }}
      </form.Field>

      {engineLabels.length > 0 && (
        <section className="flex flex-col gap-2">
          <p className="text-sm text-muted-foreground">
            Set in the host's <code>daemon.json</code>, read by <code>engine.labels.&lt;key&gt;</code>:
          </p>
          <ul className="flex flex-wrap gap-1.5">
            {engineLabels.map(([key, value]) => (
              <li key={key} className="max-w-full">
                <NodeLabelBadge name={key} value={value} source="engine" />
              </li>
            ))}
          </ul>
        </section>
      )}

      <form.Subscribe selector={state => [state.values.rows, errorText([state.errorMap.onSubmit])] as const}>
        {([rows, formError]) => {
          const isValid = rows.every(row => labelProblem(row, rows) === null);
          const canSave = isValid && !changesNothing(labelChanges(baseline, rows));

          return (
            <>
              {formError && <FieldError>{formError}</FieldError>}
              <DialogFooter>
                <DialogClose render={<Button type="button" variant="outline" />}>
                  {m.cluster_labels_cancel()}
                </DialogClose>
                <PendingButton
                  type="submit"
                  pending={save.isPending}
                  pendingLabel={m.cluster_labels_saving()}
                  icon={<SaveIcon data-icon="inline-start" />}
                  disabled={!canSave}
                >
                  {m.cluster_labels_save()}
                </PendingButton>
              </DialogFooter>
            </>
          );
        }}
      </form.Subscribe>
    </form>
  );
}
