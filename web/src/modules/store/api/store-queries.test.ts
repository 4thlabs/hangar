import { MutationObserver, QueryObserver } from "@tanstack/react-query";
import { describe, expect, it, vi } from "vitest";
import { createQueryClient } from "#libs/api";
import {
  getDockerProjectsMockHandler,
  getEditorReadMockHandler,
  getEditorWriteMockHandler,
  getStoreInstallMockHandler,
  getStoreUninstallMockHandler,
} from "#libs/api/mock";
import { countCalls, network, problem, versioned } from "#mock/network.ts";
import { allDockerQueries, dockerQueries } from "#modules/common/api/docker-queries.ts";
import { storeMutations, storeQueries } from "#modules/store/api/store-queries.ts";

/** A client whose apps a page shows, once read, and the calls made: its `stop` ends the page's observer. */
async function dockerShown() {
  const calls = countCalls();
  const client = createQueryClient();

  network.use(getDockerProjectsMockHandler(versioned([])));

  const stop = new QueryObserver(client, dockerQueries.projects()).subscribe(() => {});

  await vi.waitFor(() => expect(calls("GET /api/docker/apps")).toBe(1));

  return { calls, client, stop };
}

describe("storeQueries", () => {
  it("reads a fresh file anew for each observer, inside the client's default second too", async () => {
    const calls = countCalls();
    const client = createQueryClient();
    const observe = () => new QueryObserver(client, storeQueries.freshFile("alpha", "compose.yml")).subscribe(() => {});

    network.use(getEditorReadMockHandler());

    // The first observer stays: with none, its `gcTime` of 0 would drop the read, which the next would make anyway.
    observe();
    await vi.waitFor(() => expect(calls("GET /api/store/apps/alpha/file")).toBe(1));

    observe();
    await vi.waitFor(() => expect(calls("GET /api/store/apps/alpha/file")).toBe(2));
  });
});

describe("storeMutations", () => {
  it("reads Docker again after an install, even one refused, without waiting for it", async () => {
    const { calls, client, stop } = await dockerShown();

    network.use(getStoreInstallMockHandler());
    await new MutationObserver(client, storeMutations.install()).mutate({ id: "alpha" });
    await vi.waitFor(() => expect(calls("GET /api/docker/apps")).toBe(2));

    network.use(
      getStoreInstallMockHandler(() => {
        throw problem(500, "the install failed");
      }),
    );

    await expect(new MutationObserver(client, storeMutations.install()).mutate({ id: "alpha" })).rejects.toThrow();
    await vi.waitFor(() => expect(calls("GET /api/docker/apps")).toBe(3));
    stop();
  });

  it("ends an install without waiting for the Docker reads", async () => {
    const { client, stop } = await dockerShown();
    let answer = () => {};
    const answered = new Promise<void>(resolve => (answer = resolve));

    // Held until the install has ended, as a daemon down through its retries.
    network.use(
      getStoreInstallMockHandler(),
      getDockerProjectsMockHandler(async () => {
        await answered;

        return versioned([]);
      }),
    );

    await new MutationObserver(client, storeMutations.install()).mutate({ id: "alpha" });

    expect(client.isFetching({ queryKey: allDockerQueries })).toBe(1);
    answer();
    await vi.waitFor(() => expect(client.isFetching({ queryKey: allDockerQueries })).toBe(0));
    stop();
  });

  it("reads Docker again after an uninstall, without waiting for it", async () => {
    const { calls, client, stop } = await dockerShown();

    network.use(getStoreUninstallMockHandler());
    await new MutationObserver(client, storeMutations.uninstall()).mutate({ id: "alpha" });

    await vi.waitFor(() => expect(calls("GET /api/docker/apps")).toBe(2));
    stop();
  });

  it("reads Docker again at once after a save that changed a compose file, and only then", async () => {
    const { calls, client, stop } = await dockerShown();

    const save = () =>
      new MutationObserver(client, storeMutations.writeFile()).mutate({
        id: "alpha",
        params: { path: "compose.yml" },
        data: { source: "services: {}\n" },
      });

    network.use(getEditorWriteMockHandler({ composeChanged: false }));
    await save();
    expect(calls("GET /api/docker/apps")).toBe(1);

    network.use(getEditorWriteMockHandler({ composeChanged: true }));
    await save();
    await vi.waitFor(() => expect(calls("GET /api/docker/apps")).toBe(2));
    stop();
  });
});
