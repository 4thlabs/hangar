import { cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import type {
  DockerChange,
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
  getSwarmTasksMockHandler,
  getSwarmViewMockHandler,
} from "#libs/api/mock";
import { coded, countCalls, events, feed, network } from "#mock/network.ts";
import { renderAt } from "#mock/page.tsx";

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

/** What `/cluster` calls: the swarm as `view`, and the Docker changes, a feed the test sends on. */
function clusterPage(view: SwarmView = manager) {
  const changes = feed<DockerChange>("/api/docker/changes");

  network.use(getSwarmViewMockHandler(view), changes.handler);

  return { changes };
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
});

describe("/cluster", () => {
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

  it("reads the join commands when asked, again each time the dialog opens, and never on a change of the swarm", async () => {
    const calls = countCalls();
    const { changes } = clusterPage();

    network.use(
      getSwarmJoinCommandsMockHandler({
        worker: "docker swarm join --token SWMTKN-1-worker 10.0.0.1:2377",
        manager: "docker swarm join --token SWMTKN-1-manager 10.0.0.1:2377",
      }),
    );

    renderAt("/cluster");

    fireEvent.click(await screen.findByRole("button", { name: "Tokens" }));
    expect(calls("GET /api/docker/swarm/join-commands")).toBe(0);

    fireEvent.click(await screen.findByRole("button", { name: "Show the commands" }));
    expect(await screen.findByText("docker swarm join --token SWMTKN-1-worker 10.0.0.1:2377")).toBeDefined();

    const reads = calls("GET /api/docker/swarm");

    changes.send("swarm");
    await waitFor(() => expect(calls("GET /api/docker/swarm")).toBeGreaterThan(reads));
    expect(calls("GET /api/docker/swarm/join-commands")).toBe(1);

    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    fireEvent.click(screen.getByRole("button", { name: "Tokens" }));
    fireEvent.click(await screen.findByRole("button", { name: "Show the commands" }));

    await screen.findByText("docker swarm join --token SWMTKN-1-worker 10.0.0.1:2377");
    expect(calls("GET /api/docker/swarm/join-commands")).toBe(2);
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
});
