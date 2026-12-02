import type { QueryClient } from "@tanstack/react-query";
import type { ServerHealth } from "#libs/api";
import { toast } from "#modules/common/ui/toast.tsx";
import { readServerHealth } from "#modules/settings/api/server-health.ts";
import { readSelfUpdate } from "#modules/settings/api/settings-queries.ts";
import { rememberHangarUpdated } from "#modules/settings/helpers/hangar-updated.ts";
import { waitForHangar, type HangarPhase, type HangarUpdateEnd } from "#modules/settings/helpers/wait-for-hangar.ts";
import { m } from "#paraglide/messages.js";

/**
 * Follows Hangar's update of itself, started on the server that answered `before`, in a toast that spins until it
 * ends: it reloads the page once another server answers, after keeping that Hangar was updated for the page it
 * loads, and else says how it ended in the same toast. It runs apart from React: leaving the settings does not stop
 * it.
 */
export function followHangarUpdate(queryClient: QueryClient, before: ServerHealth): void {
  const id = toast.add({
    type: "loading",
    title: m.settings_hangar_updating(),
    description: m.settings_hangar_updating_message(),
  });

  const wait = waitForHangar(before.startedAt, {
    readHealth: readServerHealth,
    readStatus: () => readSelfUpdate(queryClient),
    onPhase: phase => toast.update(id, { description: phaseMessage(phase) }),
  });

  wait.then(
    end => showEnd(id, end),
    (failure: unknown) => {
      // The wait catches each read's failure: one that rejects is a bug of its own, and the toast would spin forever.
      console.error("waiting for Hangar's update", failure);
      showEnd(id, { kind: "timed_out" });
    },
  );
}

/** What the toast says while the update runs, by what the wait sees. */
function phaseMessage(phase: HangarPhase): string {
  switch (phase) {
    case "running":
      return m.settings_hangar_updating_message();
    case "away":
      return m.settings_hangar_restarting_message();
  }
}

/**
 * Ends the toast `id` as the update ended: the page reloads for a new server, whose toast spins until it unloads; the
 * two timeouts stay until closed, with a Reload.
 */
function showEnd(id: string, end: HangarUpdateEnd): void {
  const reload = { children: m.settings_hangar_reload(), onClick: () => window.location.reload() };

  switch (end.kind) {
    case "restarted":
      rememberHangarUpdated(end.version);
      window.location.reload();

      return;
    case "up_to_date":
      toast.update(id, {
        type: "success",
        title: m.settings_hangar_up_to_date(),
        description: m.settings_hangar_up_to_date_message(),
      });

      return;
    case "failed":
      toast.update(id, {
        type: "error",
        title: m.settings_hangar_failed(),
        description: m.settings_hangar_failed_message(),
      });

      return;
    case "timed_out":
      toast.update(id, {
        type: "error",
        title: m.settings_hangar_timed_out(),
        description: m.settings_hangar_timed_out_message(),
        actionProps: reload,
        timeout: 0,
      });

      return;
    case "still_running":
      toast.update(id, {
        type: "error",
        title: m.settings_hangar_still_running(),
        description: m.settings_hangar_still_running_message(),
        actionProps: reload,
        timeout: 0,
      });

      return;
  }
}
