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
import { countCalls, network, problem } from "#mock/network.ts";
import { dockerQueries } from "#modules/common/api/docker-queries.ts";
import { storeMutations, storeQueries } from "#modules/store/api/store-queries.ts";

/** A client whose apps a page shows, once read, and the calls made: its `stop` ends the page's poll. */
async function dockerShown() {
  const calls = countCalls();
  const client = createQueryClient();

  network.use(getDockerProjectsMockHandler([]));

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
  it("reads Docker again at once after an install, even one refused", async () => {
    const { calls, client, stop } = await dockerShown();

    network.use(getStoreInstallMockHandler());
    await new MutationObserver(client, storeMutations.install()).mutate({ id: "alpha" });
    expect(calls("GET /api/docker/apps")).toBe(2);

    network.use(
      getStoreInstallMockHandler(() => {
        throw problem(500, "the install failed");
      }),
    );

    await expect(new MutationObserver(client, storeMutations.install()).mutate({ id: "alpha" })).rejects.toThrow();
    expect(calls("GET /api/docker/apps")).toBe(3);
    stop();
  });

  it("reads Docker again at once after an uninstall", async () => {
    const { calls, client, stop } = await dockerShown();

    network.use(getStoreUninstallMockHandler());
    await new MutationObserver(client, storeMutations.uninstall()).mutate({ id: "alpha" });

    expect(calls("GET /api/docker/apps")).toBe(2);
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
