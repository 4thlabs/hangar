import type { QueryKey } from "@tanstack/react-query";
import {
  getSwarmChangeLabelsMutationOptions,
  getSwarmChangeNodeMutationOptions,
  getSwarmInitMutationOptions,
  getSwarmJoinCommandsQueryOptions,
  getSwarmJoinMutationOptions,
  getSwarmRemoveMutationOptions,
  getSwarmRotateTokenMutationOptions,
  getSwarmTasksQueryOptions,
  getSwarmViewQueryKey,
  getSwarmViewQueryOptions,
} from "#libs/api";
import { dockerPollMs } from "#modules/common/api/docker-queries.ts";
import { readValue } from "#modules/common/helpers/read-value.ts";

/**
 * The key of the join commands, outside the Docker reads: they carry the tokens, and are read when the dialog asks for
 * them alone, never again by a change of the swarm, nor by a read again of every Docker read.
 */
const joinCommandsKey: QueryKey = ["swarm-join-commands"];

/** What a change of the swarm makes stale: the swarm, and the tasks of its stacks under it. */
const staleAfterSwarmChange: readonly QueryKey[] = [getSwarmViewQueryKey()];

/** The reads of `/cluster`. */
export const clusterQueries = {
  /** The swarm as the server's node sees it, polled as the Docker reads are. Warmed. */
  view: () => getSwarmViewQueryOptions({ query: { refetchInterval: dockerPollMs, select: readValue } }),
  /** The tasks of a stack, current and past, polled as the Docker reads are while its sheet is open. */
  tasks: (stack: string) => getSwarmTasksQueryOptions(stack, { query: { refetchInterval: dockerPollMs } }),
  /**
   * The join commands, read anew each time the dialog opens, and forgotten as it closes: they carry the swarm's tokens,
   * so their `gcTime` of 0 overrides the client's, which keeps a read until the page is reloaded.
   */
  joinCommands: () =>
    getSwarmJoinCommandsQueryOptions({ query: { queryKey: joinCommandsKey, staleTime: 0, gcTime: 0, retry: false } }),
};

/** The changes of `/cluster`, each reading again what it makes stale. */
export const clusterMutations = {
  init: () => getSwarmInitMutationOptions({ mutation: { meta: { invalidates: staleAfterSwarmChange } } }),
  join: () => getSwarmJoinMutationOptions({ mutation: { meta: { invalidates: staleAfterSwarmChange } } }),
  changeNode: () => getSwarmChangeNodeMutationOptions({ mutation: { meta: { invalidates: staleAfterSwarmChange } } }),
  changeLabels: () =>
    getSwarmChangeLabelsMutationOptions({ mutation: { meta: { invalidates: staleAfterSwarmChange } } }),
  remove: () => getSwarmRemoveMutationOptions({ mutation: { meta: { invalidates: staleAfterSwarmChange } } }),
  /** A rotated token makes the commands shown stale. */
  rotateToken: () => getSwarmRotateTokenMutationOptions({ mutation: { meta: { invalidates: [joinCommandsKey] } } }),
};

/** What a stack's deploy makes stale: read again as its stream opens, as it ends, and as it fails. */
export const staleAfterDeploy: readonly QueryKey[] = staleAfterSwarmChange;
