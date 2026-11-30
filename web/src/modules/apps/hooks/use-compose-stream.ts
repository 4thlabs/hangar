import { useQueryClient } from "@tanstack/react-query";
import {
  getComposeOutputUrl,
  getComposeRunUrl,
  type ComposeBatch,
  type ComposeEvent,
  type ComposeRequest,
} from "#libs/api";
import { composeQueries } from "#modules/apps/api/compose-queries.ts";
import {
  applyComposeEvents,
  emptyComposeOutput,
  type ComposeOutputState,
} from "#modules/apps/helpers/compose-output.ts";
import { allDockerQueries } from "#modules/common/api/docker-queries.ts";
import { describeError } from "#modules/common/helpers/error-message.ts";
import { useEventStream } from "#modules/common/hooks/use-event-stream.ts";
import { m } from "#paraglide/messages.js";

/**
 * The output of one batch at a time: one this page starts, or one the server runs already, read again from its start.
 * A batch is started by `start`, from a click, never from an effect, which StrictMode runs twice: each call is a batch
 * on the server. Closing the stream, by `stop` or as the component goes, stops nothing there; one cut before its `end`
 * goes on there all the same, and the listing says how it ends.
 */
export function useComposeStream() {
  const queryClient = useQueryClient();
  // A batch this page started is listed once its stream opens, for the page to show it again once the panel is closed.
  const readBatchesAgain = () => void queryClient.invalidateQueries({ queryKey: composeQueries.batches().queryKey });
  // Its end, and what it changed of the apps: the server reads the containers again before the stream ends. Also once
  // the stream failed or was closed, the batches among them: the batch may have ended, or goes on, and the page shows it.
  const readDockerAgain = () => void queryClient.invalidateQueries({ queryKey: allDockerQueries });

  const stream = useEventStream<ComposeEvent, ComposeOutputState>(() => emptyComposeOutput([]), {
    // The lines come in bursts, as an image's layers are pulled, and the output keeps a bounded number of them.
    fold: applyComposeEvents,
    isEnd: event => event.kind === "end",
    requiresEnd: true,
    onOpen: readBatchesAgain,
    onEnd: readDockerAgain,
    onFail: readDockerAgain,
  });

  const { status, failure } = stream;
  const isFailed = status === "error";

  return {
    output: stream.state,
    status,
    error: isFailed ? (failure === null ? m.apps_compose_cut_short() : describeError(failure)) : null,
    /** Starts a batch of `request`, and reads its output, laid out once its first event, the batch, says its apps' order. */
    start: (request: ComposeRequest) =>
      stream.read(getComposeRunUrl(), emptyComposeOutput([]), {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(request),
      }),
    /** Reads the output of `batch`, which runs already, from its start. */
    follow: (batch: ComposeBatch) => stream.read(getComposeOutputUrl(batch.id), emptyComposeOutput(batch.apps)),
    /**
     * Stops reading: the batch goes on, which the Docker reads, read again, show, unless the stream had ended already
     * and read them then.
     */
    stop: () => {
      stream.stop();

      if (status === "connecting" || status === "connected") {
        readDockerAgain();
      }
    },
  };
}
