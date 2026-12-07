import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { afterEach, describe, expect, it, vi } from "vitest";
import type {
  NodeChange,
  NodeLabelChanges,
  StackDeployEvent,
  StackTask,
  SwarmCluster,
  SwarmInit,
  SwarmJoin,
  SwarmNode,
  SwarmView,
} from "#libs/api";
import {
  getSwarmChangeLabelsMockHandler,
  getSwarmChangeNodeMockHandler,
  getSwarmDeployMockHandler,
  getSwarmInitMockHandler,
  getSwarmJoinCommandsMockHandler,
  getSwarmJoinMockHandler,
  getSwarmRemoveMockHandler,
  getSwarmTasksMockHandler,
  getSwarmViewMockHandler,
} from "#libs/api/mock";
import { coded, countCalls, events, followFeed, mockVersion, network, problem, versioned } from "#mock/network.ts";
import { followed, heldRead, leavingFor, renderAt, tell } from "#mock/page.tsx";

/** A ready, active node `id`, of `role`. */
function node(id: string, role: SwarmNode["role"], overrides: Partial<SwarmNode> = {}): SwarmNode {
  return {
    id,
    hostname: id,
    role,
    status: "ready",
    availability: "active",
    isRaftMember: role !== "worker",
    cpus: 4,
    memoryBytes: 8 * 1024 ** 3,
    engineVersion: "29.0.0",
    labels: {},
    engineLabels: {},
    tasks: 0,
    actions: [],
    ...overrides,
  };
}

/** A cluster of two managers and a worker, the server's node `nas`, running `miniflux`; `glance` is not deployed. */
const cluster: SwarmCluster = {
  id: "abcdef0123456789",
  currentNodeId: "nas",
  managers: 2,
  faultTolerance: 0,
  nodes: [
    node("nas", "leader", { tasks: 2, actions: ["demote", "drain"], labels: { disk: "ssd" } }),
    node("pi", "manager", { actions: ["demote", "drain"] }),
    node("zeta", "worker", { status: "down", actions: ["promote", "drain", "remove"], engineLabels: { gpu: "1" } }),
  ],
  stacks: [
    {
      name: "glance",
      health: "undeployed",
      running: 0,
      desired: 0,
      placement: [],
      manageable: true,
    },
    {
      name: "miniflux",
      health: "partial",
      running: 1,
      desired: 2,
      placement: [{ nodeId: "nas", hostname: "nas", tasks: 1 }],
      manageable: true,
    },
    {
      name: "whoami",
      health: "running",
      running: 1,
      desired: 1,
      placement: [{ nodeId: "pi", hostname: "pi", tasks: 1 }],
      manageable: false,
    },
  ],
};

const manager: SwarmView = { state: "manager", ...cluster };

/** What `/cluster` calls: the swarm as `view`, built from the swarm alone, as the server's read lists it. */
function clusterPage(view: SwarmView = manager) {
  network.use(getSwarmViewMockHandler(versioned(view, [{ kind: "swarm", version: mockVersion }])));
}

/** Gives the page time to read what it would read: a read with no answer held takes a few milliseconds. */
async function settle() {
  await act(() => new Promise(resolve => setTimeout(resolve, 50)));
}

/** An open stack's tasks' poll, its 10 seconds passed on timers the test fakes. */
async function nextPoll() {
  await act(() => vi.advanceTimersByTimeAsync(10_000));
}

/** The names of the stacks the table lists, in its order. */
function stackRows(): string[] {
  const table = screen.getByRole("region", { name: "Stacks" });

  return within(table)
    .getAllByRole("row")
    .slice(1)
    .map(row => within(row).getAllByRole("button")[0]?.textContent ?? "");
}

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("/cluster", () => {
  it("keeps the page it leaves until the swarm is read, then shows it whole, with no wait", async () => {
    const read = heldRead();

    network.use(
      getSwarmViewMockHandler(async () => {
        await read.hold();

        return versioned(manager, [{ kind: "swarm", version: mockVersion }]);
      }),
    );

    const page = await leavingFor("/cluster");

    await read.asked();
    expect(page.isLeftShown()).toBe(true);
    expect(screen.queryByRole("heading", { name: "Cluster" })).toBeNull();

    await read.release();

    expect(await screen.findByRole("heading", { name: "Cluster" })).toBeDefined();
    expect(screen.getByText(/abcdef012345 · 3 nodes · 2 managers/)).toBeDefined();
    expect(page.pendings()).toEqual([]);
  });

  it("shows why the swarm could not be read from its loader, with a Retry, in the page rather than the frame's error", async () => {
    network.use(
      getSwarmViewMockHandler(() => {
        throw problem(404, "no daemon");
      }),
    );

    renderAt("/cluster");

    expect(await screen.findByText("Swarm unavailable")).toBeDefined();
    expect(screen.getByRole("button", { name: "Retry" })).toBeDefined();
    expect(screen.queryByText("Could not open this page")).toBeNull();
  });

  it("shows the nodes of a manager's cluster and its stacks, the apps no stack runs yet among them", async () => {
    clusterPage();
    renderAt("/cluster");

    expect(await screen.findByText(/abcdef012345 · 3 nodes · 2 managers/)).toBeDefined();
    expect(screen.getByText("(tolerates 0 failures)", { exact: false })).toBeDefined();
    expect(stackRows()).toEqual(["glance", "miniflux", "whoami"]);

    const nas = screen.getByRole("region", { name: "nas" });

    expect(within(nas).getByText("Leader")).toBeDefined();
    expect(within(nas).getByText("2 tasks")).toBeDefined();
    expect(within(nas).getByText("disk=ssd")).toBeDefined();
    expect(within(screen.getByRole("region", { name: "zeta" })).getByText("Unreachable")).toBeDefined();
    expect(screen.getByText("Not deployed")).toBeDefined();
  });

  it("keeps the stacks of the filters of the URL, then orders them by a column", async () => {
    clusterPage();
    renderAt("/cluster?origin=hangar");

    await screen.findByText("miniflux");
    expect(stackRows()).toEqual(["glance", "miniflux"]);

    fireEvent.click(within(screen.getByRole("table")).getByRole("button", { name: "Health" }));
    await waitFor(() => expect(stackRows()).toEqual(["miniflux", "glance"]));
  });

  it("says what a node in no swarm can do, and refuses an address under its field", async () => {
    const posted: SwarmInit[] = [];

    clusterPage({ state: "inactive" });
    network.use(
      getSwarmInitMockHandler(async ({ request }) => {
        posted.push(await request.json());

        throw coded(400, {
          code: "swarm.invalid_address",
          params: { address: "eth 0" },
          message: "eth 0 is not an address",
        });
      }),
    );

    renderAt("/cluster");

    expect(await screen.findByText("No swarm")).toBeDefined();

    fireEvent.change(screen.getAllByLabelText("Advertised address")[0]!, { target: { value: " eth 0 " } });
    fireEvent.click(screen.getByRole("button", { name: "Create the cluster" }));

    expect(await screen.findByText("eth 0 is not an address.")).toBeDefined();
    expect(posted).toEqual([{ advertiseAddress: "eth 0" }]);
    expect(screen.getAllByLabelText("Advertised address")[0]!.getAttribute("aria-invalid")).toBe("true");
  });

  it("asks for a token before joining, and puts the server's refusal of one under it", async () => {
    const posted: SwarmJoin[] = [];
    const calls = countCalls();

    clusterPage({ state: "inactive" });
    network.use(
      getSwarmJoinMockHandler(async ({ request }) => {
        posted.push(await request.json());

        throw coded(400, {
          code: "swarm.invalid_token",
          message: "this is not a join token: it starts with SWMTKN-1-",
        });
      }),
    );

    renderAt("/cluster");

    fireEvent.change(await screen.findByLabelText("Address of a manager"), { target: { value: "10.0.0.1:2377" } });
    fireEvent.click(screen.getByRole("button", { name: "Join" }));

    expect(await screen.findByText("Enter the token.")).toBeDefined();
    expect(calls("POST /api/docker/swarm/join")).toBe(0);

    fireEvent.change(screen.getByLabelText("Token"), { target: { value: "nope" } });
    fireEvent.click(screen.getByRole("button", { name: "Join" }));

    expect(await screen.findByText("Invalid token: it starts with SWMTKN-1-.")).toBeDefined();
    expect(posted).toEqual([{ managerAddress: "10.0.0.1:2377", token: "nope", advertiseAddress: null }]);
  });

  it("says a worker knows the managers alone", async () => {
    clusterPage({ state: "worker", managers: ["10.0.0.1:2377"] });
    renderAt("/cluster");

    expect(await screen.findByText("This node is a worker")).toBeDefined();
    expect(screen.getByText(/on a manager \(10\.0\.0\.1:2377\)/)).toBeDefined();
    expect(screen.queryByRole("button", { name: "Tokens" })).toBeNull();
  });

  it("asks before demoting the node Hangar runs on, saying what it costs, then reads the swarm again", async () => {
    const changed: NodeChange[] = [];
    const calls = countCalls();

    clusterPage();
    network.use(
      getSwarmChangeNodeMockHandler(async ({ request }) => {
        changed.push(await request.json());
      }),
    );

    renderAt("/cluster");

    const nas = await screen.findByRole("region", { name: "nas" });

    fireEvent.click(within(nas).getByRole("button", { name: "Demote" }));

    expect(await screen.findByText("Demote nas?")).toBeDefined();
    expect(screen.getByText("The cluster will then tolerate 0 manager failures.")).toBeDefined();
    expect(screen.getByText("Hangar runs on this node: as a worker, it will no longer see the cluster.")).toBeDefined();

    const reads = calls("GET /api/docker/swarm");

    fireEvent.click(screen.getByRole("button", { name: "Confirm" }));

    expect(await screen.findByText("nas is now a worker.")).toBeDefined();
    expect(changed).toEqual([{ action: "demote" }]);
    await waitFor(() => expect(calls("GET /api/docker/swarm")).toBeGreaterThan(reads));
  });

  it("says why the server refused a node action", async () => {
    clusterPage();
    network.use(
      getSwarmChangeNodeMockHandler(() => {
        throw coded(409, {
          code: "swarm.daemon_refused",
          params: { message: "can't find manager in raft memberlist" },
          message: "Docker refused: can't find manager in raft memberlist",
        });
      }),
    );

    renderAt("/cluster");

    fireEvent.click(within(await screen.findByRole("region", { name: "pi" })).getByRole("button", { name: "Drain" }));
    fireEvent.click(await screen.findByRole("button", { name: "Confirm" }));

    expect(await screen.findByText("Drain: failed")).toBeDefined();
    expect(screen.getByText("Docker refused: can't find manager in raft memberlist.")).toBeDefined();
  });

  it("saves what changed of a node's labels alone", async () => {
    const saved: NodeLabelChanges[] = [];

    clusterPage();
    network.use(
      getSwarmChangeLabelsMockHandler(async ({ request }) => {
        saved.push(await request.json());
      }),
    );

    renderAt("/cluster");

    fireEvent.click(within(await screen.findByRole("region", { name: "nas" })).getByRole("button", { name: "Labels" }));
    fireEvent.click(await screen.findByRole("button", { name: "Add a label" }));

    const keys = screen.getAllByLabelText("Key");

    fireEvent.change(keys.at(-1)!, { target: { value: "gpu type" } });

    expect(await screen.findByText(/Key: letters, digits/)).toBeDefined();
    expect(screen.getByRole("button", { name: "Save" }).hasAttribute("disabled")).toBe(true);

    fireEvent.change(keys.at(-1)!, { target: { value: "gpu" } });
    fireEvent.change(screen.getByLabelText("Value of gpu"), { target: { value: "nvidia" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    expect(await screen.findByText("Labels of nas saved.")).toBeDefined();
    expect(saved).toEqual([{ set: { gpu: "nvidia" }, remove: [] }]);
  });

  it("reads the join commands when asked, again each time the dialog opens, and never as the swarm changes", async () => {
    const calls = countCalls();
    const follow = followFeed();

    clusterPage();
    network.use(follow.handler);
    network.use(
      getSwarmJoinCommandsMockHandler({
        worker: "docker swarm join --token SWMTKN-1-worker 10.0.0.1:2377",
        manager: "docker swarm join --token SWMTKN-1-manager 10.0.0.1:2377",
      }),
    );

    const { queryClient } = renderAt("/cluster").options.context;

    fireEvent.click(await screen.findByRole("button", { name: "Tokens" }));
    expect(calls("GET /api/docker/swarm/join-commands")).toBe(0);

    fireEvent.click(await screen.findByRole("button", { name: "Show the commands" }));
    expect(await screen.findByText("docker swarm join --token SWMTKN-1-worker 10.0.0.1:2377")).toBeDefined();

    const reads = calls("GET /api/docker/swarm");

    // Opened again as the page shows the swarm.
    await followed(follow, 2);
    await tell(follow, { kind: "swarm", failing: false, version: "v2" });
    await waitFor(() => expect(calls("GET /api/docker/swarm")).toBeGreaterThan(reads));
    expect(calls("GET /api/docker/swarm/join-commands")).toBe(1);

    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    // Dropped from the cache as the dialog closed: the tokens are kept nowhere.
    await waitFor(() => expect(queryClient.getQueryData(["swarm-join-commands"])).toBeUndefined());
    fireEvent.click(screen.getByRole("button", { name: "Tokens" }));
    fireEvent.click(await screen.findByRole("button", { name: "Show the commands" }));

    await screen.findByText("docker swarm join --token SWMTKN-1-worker 10.0.0.1:2377");
    expect(calls("GET /api/docker/swarm/join-commands")).toBe(2);
  });

  it("marks the swarm disconnected while the server's reloads of it fail, its last read kept", async () => {
    const follow = followFeed();

    clusterPage();
    network.use(follow.handler);
    renderAt("/cluster");
    await screen.findByRole("region", { name: "nas" });

    // Opened again as the page shows the swarm.
    await followed(follow, 2);
    await tell(follow, { kind: "swarm", failing: true, version: null });

    expect(await screen.findByRole("status")).toHaveProperty("textContent", "Disconnected");
    expect(screen.getByRole("region", { name: "nas" })).toBeDefined();

    await tell(follow, { kind: "swarm", failing: false, version: "v2" });

    await waitFor(() => expect(screen.queryByRole("status")).toBeNull());
  });

  it("reads the swarm once as the page loads and its stream opens, and not again as the containers change", async () => {
    const calls = countCalls();
    const follow = followFeed();

    clusterPage();
    network.use(follow.handler);
    renderAt("/cluster");
    await screen.findByRole("region", { name: "nas" });

    // Opened again as the page shows the swarm, whose read holds no version of the containers.
    await followed(follow, 2);
    await tell(follow, { kind: "containers", failing: false, version: "v2" });
    await settle();

    expect(calls("GET /api/docker/swarm")).toBe(1);
  });

  it("reads the swarm again as it changes, and not an open stack's tasks, which hold no version", async () => {
    const calls = countCalls();
    const follow = followFeed();

    clusterPage();
    network.use(follow.handler, getSwarmTasksMockHandler([]));
    renderAt("/cluster");
    fireEvent.click(await screen.findByRole("button", { name: "Open whoami" }));
    await waitFor(() => expect(calls("GET /api/docker/swarm/stacks/whoami/tasks")).toBe(1));

    await followed(follow, 2);
    await tell(follow, { kind: "swarm", failing: false, version: "v2" });
    await waitFor(() => expect(calls("GET /api/docker/swarm")).toBe(2));
    await settle();

    expect(calls("GET /api/docker/swarm/stacks/whoami/tasks")).toBe(1);
  });

  it("deploys an app no stack runs yet, its output as it comes, then reads the swarm again", async () => {
    const calls = countCalls();

    clusterPage();
    network.use(
      getSwarmDeployMockHandler(
        events<StackDeployEvent>([
          {
            kind: "started",
            commandLine: "docker stack deploy -c compose.yml -c compose.swarm.yml --detach=false glance",
          },
          { kind: "line", line: "Creating service glance_glance" },
          { kind: "end", error: null },
        ]),
      ),
    );

    renderAt("/cluster");

    fireEvent.click(await screen.findByRole("button", { name: "Open glance" }));
    expect(await screen.findByText(/Not deployed yet/)).toBeDefined();

    const reads = calls("GET /api/docker/swarm");

    fireEvent.click(screen.getByRole("button", { name: "Deploy" }));

    expect(await screen.findByText("Creating service glance_glance")).toBeDefined();
    expect(await screen.findByText("Deployed")).toBeDefined();
    expect(
      screen.getByText("docker stack deploy -c compose.yml -c compose.swarm.yml --detach=false glance"),
    ).toBeDefined();

    await waitFor(() => expect(calls("GET /api/docker/swarm")).toBeGreaterThan(reads));
  });

  it("says why a deploy failed, in the words of its code", async () => {
    clusterPage();
    network.use(
      getSwarmDeployMockHandler(
        events<StackDeployEvent>([
          { kind: "started", commandLine: "docker stack deploy miniflux" },
          {
            kind: "end",
            error: {
              code: "swarm.deploy_failed",
              params: { stack: "miniflux" },
              message: "the deploy of the stack miniflux failed. See the server's log.",
            },
          },
        ]),
      ),
      getSwarmTasksMockHandler([]),
    );

    renderAt("/cluster");

    fireEvent.click(await screen.findByRole("button", { name: "Open miniflux" }));
    fireEvent.click(await screen.findByRole("button", { name: "Update" }));

    expect(await screen.findByText("The deployment of miniflux failed. See the server's log.")).toBeDefined();
    expect(screen.getByText("Failed")).toBeDefined();
  });

  it("lists a stack's tasks with Docker's reason for a failed one, and a logs button per service", async () => {
    const tasks: StackTask[] = [
      {
        id: "t1",
        name: "whoami.1",
        service: "whoami",
        node: "pi",
        desiredState: "shutdown",
        state: "failed",
        since: new Date().toISOString(),
        error: "task: non-zero exit (1)",
      },
    ];

    clusterPage();
    network.use(getSwarmTasksMockHandler(tasks));
    renderAt("/cluster");

    fireEvent.click(await screen.findByRole("button", { name: "Open whoami" }));

    expect(await screen.findByText("task: non-zero exit (1)")).toBeDefined();
    expect(screen.getByRole("button", { name: "View the logs of whoami" })).toBeDefined();
    expect(screen.queryByRole("button", { name: "Update" })).toBeNull();
  });

  it("reads an open stack's tasks again at each poll", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });

    const calls = countCalls();

    clusterPage();
    network.use(getSwarmTasksMockHandler([]));
    renderAt("/cluster");
    fireEvent.click(await screen.findByRole("button", { name: "Open whoami" }));
    await waitFor(() => expect(calls("GET /api/docker/swarm/stacks/whoami/tasks")).toBe(1));

    await nextPoll();

    await waitFor(() => expect(calls("GET /api/docker/swarm/stacks/whoami/tasks")).toBe(2));
  });

  it("deletes a stack once asked to confirm, then closes its sheet", async () => {
    const calls = countCalls();

    clusterPage();
    network.use(getSwarmTasksMockHandler([]), getSwarmRemoveMockHandler());
    renderAt("/cluster");

    fireEvent.click(await screen.findByRole("button", { name: "Open miniflux" }));
    fireEvent.click(await screen.findByRole("button", { name: "Delete" }));

    expect(await screen.findByText("Delete miniflux from the swarm?")).toBeDefined();
    expect(calls("DELETE /api/docker/swarm/stacks/miniflux")).toBe(0);

    fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Delete" }));

    expect(await screen.findByText("miniflux was removed from the swarm.")).toBeDefined();
    expect(calls("DELETE /api/docker/swarm/stacks/miniflux")).toBe(1);
    await waitFor(() =>
      expect(screen.queryByText("The stack's tasks on each node, with the past attempts.")).toBeNull(),
    );
  });

  it("stops reading a deploy whose sheet is closed, the deploy going on on the server", async () => {
    let isCancelled = false;

    clusterPage();
    network.use(
      // By hand: orval's handler sends a finished body, and `feed()` answers a GET; this stream stays open.
      http.post("*/api/docker/swarm/stacks/:stack/deploy", () => {
        const body = new ReadableStream<Uint8Array>({
          start: controller => {
            controller.enqueue(new TextEncoder().encode(events([{ kind: "line", line: "Creating service" }])));
          },
          cancel: () => {
            isCancelled = true;
          },
        });

        return new HttpResponse(body, { headers: { "Content-Type": "text/event-stream" } });
      }),
    );

    renderAt("/cluster");

    fireEvent.click(await screen.findByRole("button", { name: "Open glance" }));
    fireEvent.click(await screen.findByRole("button", { name: "Deploy" }));
    await screen.findByText("Creating service");

    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });

    await waitFor(() => expect(isCancelled).toBe(true));
  });

  it("says why the server refused a deploy before its output, then reads the swarm again", async () => {
    const calls = countCalls();

    clusterPage();
    network.use(
      getSwarmDeployMockHandler(() => {
        throw coded(409, {
          code: "compose.app_busy",
          params: { app: "glance" },
          message: "another command holds glance",
        });
      }),
    );

    renderAt("/cluster");

    fireEvent.click(await screen.findByRole("button", { name: "Open glance" }));

    const reads = calls("GET /api/docker/swarm");

    fireEvent.click(await screen.findByRole("button", { name: "Deploy" }));

    expect(await screen.findByText("Another command runs on glance: try again once it has ended.")).toBeDefined();
    await waitFor(() => expect(calls("GET /api/docker/swarm")).toBeGreaterThan(reads));
  });

  it("says when a deploy's output was cut short before its end, then reads the swarm again", async () => {
    const calls = countCalls();

    clusterPage();
    network.use(getSwarmDeployMockHandler(events<StackDeployEvent>([{ kind: "line", line: "Creating service" }])));
    renderAt("/cluster");

    fireEvent.click(await screen.findByRole("button", { name: "Open glance" }));

    const reads = calls("GET /api/docker/swarm");

    fireEvent.click(await screen.findByRole("button", { name: "Deploy" }));

    expect(await screen.findByText("The output was cut short: the deployment goes on on the server.")).toBeDefined();
    await waitFor(() => expect(calls("GET /api/docker/swarm")).toBeGreaterThan(reads + 1));
  });

  it("locks both setup forms while one of them runs", async () => {
    let release = () => {};

    const released = new Promise<void>(resolve => {
      release = resolve;
    });

    clusterPage({ state: "inactive" });
    network.use(
      getSwarmInitMockHandler(async () => {
        await released;
      }),
    );

    renderAt("/cluster");

    fireEvent.click(await screen.findByRole("button", { name: "Create the cluster" }));

    await waitFor(() => expect(screen.getByRole("button", { name: "Join" }).hasAttribute("disabled")).toBe(true));

    release();

    expect(await screen.findByText("The cluster is created: this node is its first manager.")).toBeDefined();
    expect(screen.getByRole("button", { name: "Join" }).hasAttribute("disabled")).toBe(false);
  });

  it("waits for the join commands read again before a token can be regenerated", async () => {
    let release = () => {};

    const released = new Promise<void>(resolve => {
      release = resolve;
    });

    let reads = 0;

    clusterPage();
    network.use(
      getSwarmJoinCommandsMockHandler(async () => {
        reads += 1;

        if (reads > 1) {
          await released;
        }

        return {
          worker: "docker swarm join --token SWMTKN-1-w nas:2377",
          manager: "docker swarm join --token SWMTKN-1-m nas:2377",
        };
      }),
    );

    const { queryClient } = renderAt("/cluster").options.context;
    const regenerate = () => screen.getAllByRole("button", { name: "Regenerate" });

    fireEvent.click(await screen.findByRole("button", { name: "Tokens" }));
    fireEvent.click(await screen.findByRole("button", { name: "Show the commands" }));
    await screen.findByText("docker swarm join --token SWMTKN-1-w nas:2377");

    expect(regenerate().map(button => button.hasAttribute("disabled"))).toEqual([false, false]);

    act(() => void queryClient.invalidateQueries({ queryKey: ["swarm-join-commands"] }));

    await waitFor(() => expect(regenerate().map(button => button.hasAttribute("disabled"))).toEqual([true, true]));

    release();

    await waitFor(() => expect(regenerate().map(button => button.hasAttribute("disabled"))).toEqual([false, false]));
  });

  it("keeps a label another operator added while the labels were edited", async () => {
    const saved: NodeLabelChanges[] = [];

    const relabelled: SwarmView = {
      ...manager,
      nodes: cluster.nodes.map(each =>
        each.id === "nas" ? { ...each, labels: { disk: "ssd", zone: "attic" } } : each,
      ),
    };

    const follow = followFeed();

    clusterPage();
    network.use(
      follow.handler,
      getSwarmChangeLabelsMockHandler(async ({ request }) => {
        saved.push(await request.json());
      }),
    );

    renderAt("/cluster");

    fireEvent.click(within(await screen.findByRole("region", { name: "nas" })).getByRole("button", { name: "Labels" }));
    fireEvent.click(await screen.findByRole("button", { name: "Add a label" }));
    fireEvent.change(screen.getAllByLabelText("Key").at(-1)!, { target: { value: "gpu" } });

    // Another operator adds `zone` meanwhile: the swarm is read again under the open dialog.
    network.use(getSwarmViewMockHandler(versioned(relabelled)));
    // Opened again as the page shows the swarm.
    await followed(follow, 2);
    await tell(follow, { kind: "swarm", failing: false, version: "v2" });
    await screen.findByText("zone=attic");

    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    expect(await screen.findByText("Labels of nas saved.")).toBeDefined();
    expect(saved).toEqual([{ set: { gpu: "" }, remove: [] }]);
  });
});
