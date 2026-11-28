import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { getSwarmDeployUrl, type StackDeployEvent } from "#libs/api";
import { staleAfterDeploy } from "#modules/cluster/api/cluster-queries.ts";
import { applyDeployEvents, emptyDeployOutput, type DeployOutput } from "#modules/cluster/helpers/deploy-output.ts";
import { describeError } from "#modules/common/helpers/error-message.ts";
import { useEventStream } from "#modules/common/hooks/use-event-stream.ts";
import { m } from "#paraglide/messages.js";

/**
 * The deploy of a stack, its output as it comes. `start` is called from a click, never from an effect, which StrictMode
 * runs twice: each call is a deploy on the server. Closing the stream, by `stop` or as the component goes, stops
 * nothing there: the deploy runs to its end and notifies it.
 */
export function useStackDeploy() {
  const queryClient = useQueryClient();
  // The stack whose deploy is shown, `null` before any.
  const [stack, setStack] = useState<string | null>(null);
  const readSwarmAgain = () => staleAfterDeploy.forEach(queryKey => void queryClient.invalidateQueries({ queryKey }));

  const stream = useEventStream<StackDeployEvent, DeployOutput>(emptyDeployOutput, {
    fold: applyDeployEvents,
    isEnd: event => event.kind === "end",
    requiresEnd: true,
    onOpen: readSwarmAgain,
    onEnd: readSwarmAgain,
  });

  const { status, failure } = stream;
  const isFailed = status === "error";

  // A deploy refused, or whose output was cut short, changed the swarm as far as the page can tell: it goes on there.
  useEffect(() => {
    if (stack !== null && isFailed) {
      staleAfterDeploy.forEach(queryKey => void queryClient.invalidateQueries({ queryKey }));
    }
  }, [queryClient, stack, isFailed]);

  return {
    /** The stack whose deploy is shown, `null` for none. */
    stack,
    output: stream.state,
    status,
    /** Why the stream failed: the server refused the deploy, or the output was cut short, the deploy going on. */
    error: isFailed ? (failure === null ? m.cluster_deploy_cut_short() : describeError(failure)) : null,
    /** Whether a deploy is read: started, and not over. */
    isRunning: stack !== null && (status === "connecting" || status === "connected"),
    /** Starts the deploy of `deployed`, and reads its output. */
    start: (deployed: string) => {
      setStack(deployed);
      stream.read(getSwarmDeployUrl(deployed), emptyDeployOutput, { method: "POST" });
    },
    /** Stops reading and shows no deploy: the deploy goes on. */
    close: () => {
      stream.stop();
      setStack(null);
    },
  };
}
