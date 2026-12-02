import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowUpFromLineIcon } from "lucide-react";
import { useState } from "react";
import type { SelfUpdateView } from "#libs/api";
import { missingValue } from "#libs/format";
import { ConfirmDialog } from "#modules/common/components/confirm-dialog.tsx";
import { PendingButton } from "#modules/common/components/pending-button.tsx";
import { Pending } from "#modules/common/components/pending.tsx";
import { QueryRegion } from "#modules/common/components/region.tsx";
import { toastFailure } from "#modules/common/components/toast.ts";
import { describeError } from "#modules/common/helpers/error-message.ts";
import { Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from "#modules/common/ui/card.tsx";
import { Field, FieldDescription, FieldGroup, FieldLabel } from "#modules/common/ui/field.tsx";
import { Input } from "#modules/common/ui/input.tsx";
import { settingsMutations, settingsQueries } from "#modules/settings/api/settings-queries.ts";
import { followHangarUpdate } from "#modules/settings/components/follow-hangar-update.ts";
import { settingsLabels } from "#modules/settings/helpers/settings-labels.ts";
import { m } from "#paraglide/messages.js";

/**
 * Hangar's update of itself: the image it pulls, read from its container's compose labels, and the start of the relay
 * container that pulls it and recreates Hangar, after a confirmation; then a toast waits for the update to end.
 */
export function HangarUpdateCard() {
  const status = useQuery(settingsQueries.selfUpdate());

  return (
    <Card className="w-full max-w-2xl">
      <CardHeader>
        <CardTitle>{m.settings_hangar_title()}</CardTitle>
        <CardDescription>{m.settings_hangar_description()}</CardDescription>
      </CardHeader>
      <QueryRegion
        query={status}
        failure={m.settings_hangar_read_failed()}
        fallback={
          <CardContent>
            <Pending className="h-16 w-full" label={m.settings_hangar_reading()} />
          </CardContent>
        }
      >
        {view => <HangarUpdateContent view={view} error={status.error} />}
      </QueryRegion>
    </Card>
  );
}

type HangarUpdateContentProps = {
  view: SelfUpdateView;
  /** Why the last read failed, when the view shown is that of an earlier one. */
  error: Error | null;
};

/** The image, or why there is none, and the button that starts the update once confirmed. */
function HangarUpdateContent({ view, error }: HangarUpdateContentProps) {
  const [confirming, setConfirming] = useState(false);
  const queryClient = useQueryClient();

  // The mutation's own callbacks, not `mutate`'s, which go with the card: the wait starts even if the card is left
  // during the start, and outlives it.
  const start = useMutation({
    ...settingsMutations.startSelfUpdate(),
    onSuccess: (_started, _variables, before) => followHangarUpdate(queryClient, before),
    onError: failure => toastFailure(m.settings_hangar_start_failed(), failure),
  });

  function update() {
    setConfirming(false);
    start.mutate();
  }

  return (
    <>
      <CardContent>
        <FieldGroup>
          <Field>
            <FieldLabel htmlFor="hangar-image">{m.settings_hangar_image()}</FieldLabel>
            <Input
              id="hangar-image"
              value={view.state === "ready" ? view.image : missingValue}
              readOnly
              aria-describedby="hangar-image-status"
            />
            <FieldDescription id="hangar-image-status">
              {error && describeError(error)}
              {view.state === "ready"
                ? m.settings_hangar_tag_hint()
                : settingsLabels.selfUpdateUnavailable[view.reason]()}
            </FieldDescription>
          </Field>
        </FieldGroup>
      </CardContent>
      <CardFooter>
        <PendingButton
          type="button"
          pending={start.isPending}
          pendingLabel={m.settings_hangar_starting()}
          icon={<ArrowUpFromLineIcon data-icon="inline-start" />}
          disabled={view.state !== "ready"}
          onClick={() => setConfirming(true)}
        >
          {m.settings_hangar_update()}
        </PendingButton>
      </CardFooter>
      <ConfirmDialog
        open={confirming}
        title={m.settings_hangar_confirm_title()}
        description={m.settings_hangar_confirm_description()}
        confirmLabel={m.settings_hangar_confirm()}
        onConfirm={update}
        onCancel={() => setConfirming(false)}
      />
    </>
  );
}
