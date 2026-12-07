import { CircleAlertIcon } from "lucide-react";
import { RetryButton, type RegionFailure } from "#modules/common/components/region.tsx";
import { describeError } from "#modules/common/helpers/error-message.ts";
import { Alert, AlertAction, AlertDescription, AlertTitle } from "#modules/common/ui/alert.tsx";
import type { WidgetLook } from "#modules/widgets/helpers/widget-appearance.ts";
import { m } from "#paraglide/messages.js";
import { WidgetCard, WidgetContent, WidgetHeader } from "./widget.tsx";

/**
 * The card of a widget whose data is not in yet, of the size it will have: its frame and its title, which are the
 * card's once read, so that nothing flashes, and a still bar in its body, at once and while it waits. No pulse and no
 * spinner, as a spinner on each widget of the dashboard moves as much as a pulse (#351, the maintainer's decision of
 * 2026-12-07). A screen reader still hears that it reads, from a status line that shows nothing.
 */
export function WidgetPending({ look }: { look: WidgetLook }) {
  return (
    <WidgetCard
      className={look.className}
      aria-label={m.widgets_states_loading({ title: look.title })}
      aria-busy="true"
    >
      <WidgetHeader icon={look.icon} title={look.title} />
      <WidgetContent className="flex flex-1 items-center">
        <div data-slot="widget-skeleton" aria-hidden="true" className="h-2 w-full rounded-md bg-muted" />
        <p role="status" className="sr-only">
          {m.widgets_states_reading()}
        </p>
      </WidgetContent>
    </WidgetCard>
  );
}

type WidgetErrorProps = {
  look: WidgetLook;
  reason?: string | undefined;
  /** Reads the widget again, its region's retry. */
  retry?: (() => void) | undefined;
};

/** The card of a widget that could not load: its service did not answer, and the rest of the dashboard stands. */
export function WidgetError({ look, reason, retry }: WidgetErrorProps) {
  return (
    <WidgetCard className={look.className}>
      <WidgetHeader bordered icon={look.icon} title={look.title} />
      <WidgetContent className="flex flex-1 items-center">
        <Alert variant="destructive">
          <CircleAlertIcon aria-hidden="true" />
          <AlertTitle>{m.widgets_states_unavailable({ title: look.title })}</AlertTitle>
          <AlertDescription>
            {look.errorDescription}
            {reason && <span className="block">{reason}</span>}
          </AlertDescription>
          {retry && (
            <AlertAction>
              <RetryButton retry={retry} />
            </AlertAction>
          )}
        </Alert>
      </WidgetContent>
    </WidgetCard>
  );
}

/** The card of a widget that threw as it rendered, on data its service gave in a shape it does not expect. */
export function WidgetCardFailure({ look, retry }: { look: WidgetLook; retry: () => void }) {
  return <WidgetError look={look} reason={m.widgets_states_card_failed()} retry={retry} />;
}

/** What a widget's region shows once it failed: its service did not answer, or its card threw on the answer. */
export function WidgetFailure({ look, cause, error, retry }: RegionFailure & { look: WidgetLook }) {
  if (cause === "render") {
    return <WidgetCardFailure look={look} retry={retry} />;
  }

  return <WidgetError look={look} reason={describeError(error)} retry={retry} />;
}
