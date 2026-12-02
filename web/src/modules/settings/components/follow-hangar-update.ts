import type { QueryClient } from "@tanstack/react-query";
import type { ComponentPropsWithoutRef } from "react";
import type { ServerHealth } from "#libs/api";
import { toast } from "#modules/common/ui/toast.tsx";
import { readServerHealth } from "#modules/settings/api/server-health.ts";
import { readSelfUpdate } from "#modules/settings/api/settings-queries.ts";
import { rememberHangarUpdated } from "#modules/settings/helpers/hangar-updated.ts";
import { waitForHangar, type HangarPhase, type HangarUpdateEnd } from "#modules/settings/helpers/wait-for-hangar.ts";
import { m } from "#paraglide/messages.js";

/** What a toast of the update says at its end: its kind, its words, and the action it offers, if any. */
type HangarToast = {
  type: "success" | "error";
  title: string;
  description: string;
  actionProps?: ComponentPropsWithoutRef<"button">;
  /** 0 for a toast that stays until closed. */
  timeout?: number;
};

/**
 * Follows Hangar's update of itself, started on the server that answered `before`, in a toast that spins until it
 * ends: it reloads the page once another server answers, after keeping that Hangar was updated for the page it
 * loads, and else says how it ended in the same toast, or in a new one if the user closed it. It runs apart from
 * React: leaving the settings does not stop it.
 */
export function followHangarUpdate(queryClient: QueryClient, before: ServerHealth): void {
  let isClosed = false;

  const id = toast.add({
    type: "loading",
    title: m.settings_hangar_updating(),
    description: m.settings_hangar_updating_message(),
    onClose: () => (isClosed = true),
  });

  // The end is said even once the spinner was closed: in a toast of its own, which the closed one cannot be.
  const show = (end: HangarToast) => (isClosed ? toast.add(end) : toast.update(id, end));

  const wait = waitForHangar(before.startedAt, {
    readHealth: readServerHealth,
    readStatus: signal => readSelfUpdate(queryClient, signal),
    onPhase: phase => toast.update(id, { description: phaseMessage(phase) }),
  });

  wait.then(
    end => showEnd(end, { show, close: () => toast.close(id) }),
    (failure: unknown) => {
      // The wait catches each read's failure: one that rejects is a bug of its own, and the toast would spin forever.
      console.error("waiting for Hangar's update", failure);
      show(endToasts.timed_out());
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

/** The toast each end that has words shows. The two timeouts stay until closed, with a Reload. */
const endToasts = {
  up_to_date: (): HangarToast => ({
    type: "success",
    title: m.settings_hangar_up_to_date(),
    description: m.settings_hangar_up_to_date_message(),
  }),
  failed: (): HangarToast => ({
    type: "error",
    title: m.settings_hangar_failed(),
    description: m.settings_hangar_failed_message(),
  }),
  timed_out: (): HangarToast => ({
    type: "error",
    title: m.settings_hangar_timed_out(),
    description: m.settings_hangar_timed_out_message(),
    actionProps: reloadAction(),
    timeout: 0,
  }),
  still_running: (): HangarToast => ({
    type: "error",
    title: m.settings_hangar_still_running(),
    description: m.settings_hangar_still_running_message(),
    actionProps: reloadAction(),
    timeout: 0,
  }),
};

/** The Reload of a toast. */
function reloadAction(): ComponentPropsWithoutRef<"button"> {
  return { children: m.settings_hangar_reload(), onClick: () => window.location.reload() };
}

/** What the toast of the update does at the end the wait saw. */
type EndToast = {
  /** Shows the end in the toast, or in a new one. */
  show: (end: HangarToast) => void;
  /** Closes the toast. */
  close: () => void;
};

/**
 * Ends the toast as the update ended: the page reloads for a new server, the toast spinning until it unloads; a lost
 * session closes it, as the sign-in page takes over; any other end is said.
 */
function showEnd(end: HangarUpdateEnd, endToast: EndToast): void {
  switch (end.kind) {
    case "restarted":
      rememberHangarUpdated(end.version);
      window.location.reload();

      return;
    case "signed_out":
      endToast.close();

      return;
    case "up_to_date":
    case "failed":
    case "timed_out":
    case "still_running":
      endToast.show(endToasts[end.kind]());
  }
}
