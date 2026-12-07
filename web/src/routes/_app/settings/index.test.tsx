import { EditorView } from "@codemirror/view";
import { QueryObserver } from "@tanstack/react-query";
import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { HttpResponse } from "msw";
import { afterEach, describe, expect, it, onTestFinished, vi } from "vitest";
import {
  getConfigReadQueryKey,
  getEnvReadQueryKey,
  type EnvChanges,
  type JobRun,
  type SelfUpdateOutcome,
  type SelfUpdateView,
  type StoreStatus,
  type StoreSync,
} from "#libs/api";
import {
  getConfigReadMockHandler,
  getConfigSaveMockHandler,
  getEnvReadMockHandler,
  getEnvSaveMockHandler,
  getHealthCheckMockHandler,
  getJobsCancelMockHandler,
  getJobsListMockHandler,
  getJobsRunMockHandler,
  getSelfUpdateStartMockHandler,
  getSelfUpdateStatusMockHandler,
  getStoreAppsMockHandler,
  getStoreStatusMockHandler,
  getStoreSyncMockHandler,
} from "#libs/api/mock";
import { coded, countCalls, network, problem } from "#mock/network.ts";
import { heldRead, leavingFor, renderAt, unrenderedAt } from "#mock/page.tsx";

const running: StoreSync = {
  operation: "update",
  state: "running",
  startedAt: "2026-11-26T10:00:00.000Z",
  finishedAt: null,
  error: null,
};

/** A store cloned from its URL, no sync running. */
const cloned: StoreStatus = { url: "https://example.com/store.git", installed: true, sync: null };

/**
 * What `/settings` reads whatever its tab, as every tab stays mounted: the store's status, `cloned`, an empty
 * `.env.global` and `hangar.yml`, no job run, and Hangar's image. A test's own handlers win.
 */
function settingsPage() {
  network.use(
    getStoreStatusMockHandler(cloned),
    getEnvReadMockHandler({ variables: {} }),
    getConfigReadMockHandler({ source: "" }),
    getJobsListMockHandler([]),
    getSelfUpdateStatusMockHandler({ state: "ready", image: "ghcr.io/4thlabs/hangar:latest", run: null }),
  );
}

afterEach(() => {
  cleanup();
});

/** Types `text` at the start of the open file, as the user would. */
function typeInEditor(text: string) {
  const element = document.querySelector<HTMLElement>(".cm-editor");
  const view = element && EditorView.findFromDOM(element);

  expect(view).toBeTruthy();
  act(() => view?.dispatch({ changes: { from: 0, insert: text } }));
}

describe("/settings", () => {
  it("keeps the page it leaves until each of its tabs is read, then shows the tab asked with no wait", async () => {
    const read = heldRead();

    /** The handler's answer, once the test lets the reads go. */
    const held =
      <T,>(answer: T) =>
      async () => {
        await read.hold();

        return answer;
      };

    network.use(
      getStoreStatusMockHandler(held(cloned)),
      getEnvReadMockHandler(held({ variables: { JELLYFIN_API_KEY: "secret" } })),
      getConfigReadMockHandler(held({ source: "categories: []\n" })),
      getJobsListMockHandler(held([])),
      getSelfUpdateStatusMockHandler(
        held<SelfUpdateView>({ state: "ready", image: "ghcr.io/4thlabs/hangar:latest", run: null }),
      ),
    );

    const page = await leavingFor("/settings#env");

    await read.asked();
    expect(page.isLeftShown()).toBe(true);

    await read.release();

    expect(await screen.findByLabelText("JELLYFIN_API_KEY")).toBeDefined();
    expect(page.isLeftShown()).toBe(false);
    expect(page.pendings()).toEqual([]);
  });

  it("shows in its tab why a read of its loader failed, with a Retry, and not the frame's error", async () => {
    let isDown = true;

    settingsPage();
    network.use(
      getStoreStatusMockHandler(() => {
        if (isDown) {
          throw problem(503, "the store is busy");
        }

        return cloned;
      }),
    );

    renderAt("/settings#store");

    // The loader's read, then the card's own, which retries on: the card shows why once they failed.
    expect(await screen.findByText("Could not read the store", {}, { timeout: 8_000 })).toBeDefined();
    expect(screen.queryByText("Could not open this page")).toBeNull();

    isDown = false;
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));

    expect(await screen.findByRole("button", { name: "Update" })).toBeDefined();
  }, 10_000);

  it("reads its cards once when its link is hovered, then followed", async () => {
    const reads = countCalls();

    settingsPage();
    network.use(getStoreAppsMockHandler({ apps: [], counts: { installed: 0, available: 0 } }));
    renderAt("/store");

    const link = (await screen.findAllByRole("link", { name: "Settings" }))[0]!;

    fireEvent.mouseEnter(link);
    await waitFor(() => expect(reads("GET /api/store")).toBe(1));
    fireEvent.click(link);

    expect(await screen.findByRole("button", { name: "Update" })).toBeDefined();
    expect(reads("GET /api/store")).toBe(1);
    expect(reads("GET /api/jobs")).toBe(1);
  });
});

describe("/settings#store", () => {
  it("starts a sync, and says it runs until it ends", async () => {
    let status: StoreStatus = cloned;

    settingsPage();
    network.use(
      getStoreStatusMockHandler(() => status),
      getStoreSyncMockHandler(() => {
        status = { ...status, sync: running };

        return running;
      }),
    );

    renderAt("/settings#store");

    fireEvent.click(await screen.findByRole("button", { name: "Update" }));

    expect(await screen.findByText("Updating the store…")).toBeDefined();
    expect(await screen.findByText("The update of the store was started.")).toBeDefined();
    expect(screen.getByText("Synchronizing…").closest("button")).toHaveProperty("disabled", true);

    status = {
      ...status,
      sync: {
        ...running,
        state: "failed",
        error: { code: "store.pull_failed", message: "the store could not be pulled. See the server's log." },
      },
    };

    // The card reads the store again each second while the sync runs.
    const failed = "The update of the store failed: The store could not be pulled. See the server's log.";

    expect(await screen.findByText(failed, {}, { timeout: 3000 })).toBeDefined();
    expect(screen.getByRole("button", { name: "Update" })).toHaveProperty("disabled", false);
  });
});

describe("/settings#env", () => {
  it("hides each value until shown", async () => {
    settingsPage();
    network.use(getEnvReadMockHandler({ variables: { JELLYFIN_API_KEY: "secret" } }));
    renderAt("/settings#env");

    const value = await screen.findByLabelText<HTMLInputElement>("JELLYFIN_API_KEY");

    expect(value.type).toBe("password");
    fireEvent.click(screen.getByRole("button", { name: "Show the value of JELLYFIN_API_KEY" }));
    expect(value.type).toBe("text");
  });

  it("saves only what changed since the read, and says why a save is refused", async () => {
    const saved: EnvChanges[] = [];

    settingsPage();
    network.use(
      getEnvReadMockHandler({ variables: { KEPT: "1", SAME: "2", OLD: "3" } }),
      getEnvSaveMockHandler(async ({ request }) => {
        saved.push(await request.json());

        throw problem(400, "invalid variable name: 1BAD");
      }),
    );

    renderAt("/settings#env");

    fireEvent.change(await screen.findByLabelText("KEPT"), { target: { value: "one" } });
    fireEvent.click(screen.getByRole("button", { name: "Remove OLD" }));
    fireEvent.change(screen.getByLabelText("Name of a new variable"), { target: { value: "new_key" } });
    fireEvent.click(screen.getByRole("button", { name: "Add" }));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    expect(await screen.findByText("Invalid variable name: 1BAD.")).toBeDefined();
    // SAME, as it was read, is not sent: a change made to the file since the read stays.
    expect(saved).toEqual([{ updates: { KEPT: "one", NEW_KEY: "" }, remove: ["OLD"] }]);
  });
});

describe("/settings#env, its refusals", () => {
  it("shows a refusal of the server under the variable it names, until that value changes", async () => {
    settingsPage();
    network.use(
      getEnvReadMockHandler({ variables: { KEPT: "1", SAME: "2" } }),
      getEnvSaveMockHandler(() => {
        throw coded(400, {
          code: "env.line_break",
          params: { name: "KEPT" },
          message: "the value of KEPT holds a line break",
        });
      }),
    );

    renderAt("/settings#env");

    const kept = await screen.findByLabelText<HTMLInputElement>("KEPT");

    fireEvent.change(kept, { target: { value: "one" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    const refusal = await screen.findByText("The value of KEPT cannot contain a line break.");

    expect(kept.getAttribute("aria-invalid")).toBe("true");
    expect(kept.getAttribute("aria-describedby")).toBe(refusal.id);
    expect(screen.getAllByText("The value of KEPT cannot contain a line break.")).toHaveLength(1);
    expect(screen.getByLabelText("SAME").getAttribute("aria-invalid")).toBe("false");

    fireEvent.change(kept, { target: { value: "two" } });

    await waitFor(() => expect(screen.queryByText("The value of KEPT cannot contain a line break.")).toBeNull());
    expect(kept.getAttribute("aria-invalid")).toBe("false");
  });

  it("keeps a refusal with its variable when a row is added before it, or an earlier one removed", async () => {
    settingsPage();
    network.use(
      getEnvReadMockHandler({ variables: { KEPT: "1", SAME: "2", ZED: "3" } }),
      getEnvSaveMockHandler(() => {
        throw coded(400, { code: "env.line_break", params: { name: "SAME" }, message: "line break" });
      }),
    );

    renderAt("/settings#env");

    await screen.findByLabelText("SAME");

    const refusal = "The value of SAME cannot contain a line break.";
    // Read again each time: the rows' inputs are their places, which the variables move through.
    const describedBySame = () => screen.getByLabelText("SAME").getAttribute("aria-describedby");

    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText(refusal)).toBeDefined();

    // Added before it, by name.
    fireEvent.change(screen.getByLabelText("Name of a new variable"), { target: { value: "AAA" } });
    fireEvent.click(screen.getByRole("button", { name: "Add" }));
    await screen.findByLabelText("AAA");

    expect(screen.getByText(refusal).id).toBe(describedBySame());

    fireEvent.click(screen.getByRole("button", { name: "Remove KEPT" }));
    await waitFor(() => expect(screen.queryByLabelText("KEPT")).toBeNull());

    expect(screen.getByText(refusal).id).toBe(describedBySame());
    expect(screen.getByLabelText("AAA").getAttribute("aria-invalid")).toBe("false");
    expect(screen.getByLabelText("ZED").getAttribute("aria-invalid")).toBe("false");
  });

  it("keeps the refusal of the last variable when one is added before it", async () => {
    settingsPage();
    network.use(
      getEnvReadMockHandler({ variables: { KEPT: "1", SAME: "2", ZED: "3" } }),
      getEnvSaveMockHandler(() => {
        throw coded(400, { code: "env.line_break", params: { name: "ZED" }, message: "line break" });
      }),
    );

    renderAt("/settings#env");
    await screen.findByLabelText("ZED");

    const refusal = "The value of ZED cannot contain a line break.";

    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText(refusal)).toBeDefined();

    fireEvent.change(screen.getByLabelText("Name of a new variable"), { target: { value: "YYY" } });
    fireEvent.click(screen.getByRole("button", { name: "Add" }));
    await screen.findByLabelText("YYY");

    expect(screen.getByText(refusal).id).toBe(screen.getByLabelText("ZED").getAttribute("aria-describedby"));
    expect(screen.getByLabelText("ZED").getAttribute("aria-invalid")).toBe("true");
  });

  it("keeps a refusal when a variable is removed, then another added", async () => {
    settingsPage();
    network.use(
      getEnvReadMockHandler({ variables: { KEPT: "1", SAME: "2", ZED: "3" } }),
      getEnvSaveMockHandler(() => {
        throw coded(400, { code: "env.line_break", params: { name: "ZED" }, message: "line break" });
      }),
    );

    renderAt("/settings#env");
    await screen.findByLabelText("ZED");

    const refusal = "The value of ZED cannot contain a line break.";

    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText(refusal)).toBeDefined();

    fireEvent.click(screen.getByRole("button", { name: "Remove KEPT" }));
    await waitFor(() => expect(screen.queryByLabelText("KEPT")).toBeNull());
    fireEvent.change(screen.getByLabelText("Name of a new variable"), { target: { value: "AAA" } });
    fireEvent.click(screen.getByRole("button", { name: "Add" }));
    await screen.findByLabelText("AAA");

    expect(screen.getByText(refusal).id).toBe(screen.getByLabelText("ZED").getAttribute("aria-describedby"));
  });

  it("forgets the refusal of a variable whose secret is generated", async () => {
    settingsPage();
    network.use(
      getEnvReadMockHandler({ variables: { KEPT: "1", ZED: "3" } }),
      getEnvSaveMockHandler(() => {
        throw coded(400, { code: "env.line_break", params: { name: "ZED" }, message: "line break" });
      }),
    );

    renderAt("/settings#env");
    await screen.findByLabelText("ZED");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText("The value of ZED cannot contain a line break.")).toBeDefined();

    fireEvent.click(screen.getByRole("button", { name: "Generate a secret for ZED" }));

    expect(screen.queryByText("The value of ZED cannot contain a line break.")).toBeNull();
    expect(screen.getByLabelText("ZED").getAttribute("aria-invalid")).toBe("false");
  });

  it("forgets the refusal of a variable removed, which comes back new once added again", async () => {
    settingsPage();
    network.use(
      getEnvReadMockHandler({ variables: { KEPT: "1", ZED: "3" } }),
      getEnvSaveMockHandler(() => {
        throw coded(400, { code: "env.line_break", params: { name: "ZED" }, message: "line break" });
      }),
    );

    renderAt("/settings#env");
    await screen.findByLabelText("ZED");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText("The value of ZED cannot contain a line break.")).toBeDefined();

    fireEvent.click(screen.getByRole("button", { name: "Remove ZED" }));
    await waitFor(() => expect(screen.queryByLabelText("ZED")).toBeNull());
    fireEvent.change(screen.getByLabelText("Name of a new variable"), { target: { value: "ZED" } });
    fireEvent.click(screen.getByRole("button", { name: "Add" }));

    expect((await screen.findByLabelText("ZED")).getAttribute("aria-invalid")).toBe("false");
    expect(screen.queryByText("The value of ZED cannot contain a line break.")).toBeNull();
  });

  it("removes one variable for a double click on its Remove", async () => {
    const saved: EnvChanges[] = [];

    settingsPage();
    network.use(
      getEnvReadMockHandler({ variables: { KEPT: "1", SAME: "2" } }),
      getEnvSaveMockHandler(async ({ request }) => {
        saved.push(await request.json());

        return { variables: { SAME: "2" } };
      }),
    );

    renderAt("/settings#env");
    await screen.findByLabelText("KEPT");

    const remove = screen.getByRole("button", { name: "Remove KEPT" });

    fireEvent.click(remove);
    fireEvent.click(remove);
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(saved).toEqual([{ updates: {}, remove: ["KEPT"] }]));
  });

  it("adds nothing, and says nothing, for an Enter with no name", async () => {
    settingsPage();
    network.use(getEnvReadMockHandler({ variables: { KEPT: "1" } }));
    renderAt("/settings#env");

    const name = await screen.findByLabelText<HTMLInputElement>("Name of a new variable");

    fireEvent.keyDown(name, { key: "Enter" });

    expect(name.getAttribute("aria-invalid")).toBe("false");
    expect(screen.queryByText(/Invalid variable name/)).toBeNull();
  });

  it("retries a save the server refused, with nothing changed", async () => {
    let isDown = true;
    const calls = countCalls();

    settingsPage();
    network.use(
      getEnvReadMockHandler({ variables: { KEPT: "1" } }),
      getEnvSaveMockHandler(() => {
        if (isDown) {
          throw problem(500, "the disk is full");
        }

        return { variables: { KEPT: "one" } };
      }),
    );

    renderAt("/settings#env");

    fireEvent.change(await screen.findByLabelText("KEPT"), { target: { value: "one" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText("The disk is full.")).toBeDefined();

    isDown = false;
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    expect(await screen.findByText("The global environment was saved.")).toBeDefined();
    expect(calls("PUT /api/env")).toBe(2);
  });

  it("refuses a new name compose does not take, before any save", async () => {
    const calls = countCalls();

    settingsPage();
    network.use(getEnvReadMockHandler({ variables: { KEPT: "1" } }), getEnvSaveMockHandler({ variables: {} }));
    renderAt("/settings#env");

    const name = await screen.findByLabelText<HTMLInputElement>("Name of a new variable");

    fireEvent.change(name, { target: { value: "1bad" } });
    fireEvent.click(screen.getByRole("button", { name: "Add" }));

    expect(await screen.findByText("Invalid variable name: 1BAD.")).toBeDefined();
    expect(name.getAttribute("aria-invalid")).toBe("true");
    expect(screen.queryByLabelText("1BAD")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(screen.getAllByText("Invalid variable name: 1BAD.")).toHaveLength(1));
    expect(calls("PUT /api/env")).toBe(0);
  });
});

describe("/settings tabs", () => {
  it("read their file anew each time the page opens, as a sync may have changed it", async () => {
    const calls = countCalls();
    let source = "categories: []\n";

    settingsPage();
    network.use(getConfigReadMockHandler(() => ({ source })));

    const router = renderAt("/settings#config");

    await waitFor(() => expect(document.querySelector(".cm-content")?.textContent).toContain("categories: []"));
    await act(() => router.navigate({ to: "/$", params: { _splat: "nowhere" } }));
    source = "categories: [pulled]\n";
    await act(() => router.navigate({ to: "/settings", hash: "config" }));

    await waitFor(() => expect(document.querySelector(".cm-content")?.textContent).toContain("categories: [pulled]"));
    expect(calls("GET /api/config")).toBe(2);
    expect(calls("GET /api/env")).toBe(2);
  });

  it("read their file as the page opens, not as its link is hovered, the page then shown once they are read", async () => {
    settingsPage();

    const { queryClient, router } = unrenderedAt("/nowhere");

    await router.load();
    await router.preloadRoute({ to: "/settings" });

    expect(queryClient.getQueryData(getEnvReadQueryKey())).toBeUndefined();
    expect(queryClient.getQueryData(getConfigReadQueryKey())).toBeUndefined();

    await router.navigate({ to: "/settings" });

    expect(queryClient.getQueryData(getEnvReadQueryKey())).toEqual({ variables: {} });
    expect(queryClient.getQueryData(getConfigReadQueryKey())).toEqual({ source: "" });
  });

  it("keep what is typed in .env.global and hangar.yml as the tabs change, and read neither again", async () => {
    const calls = countCalls();

    settingsPage();
    network.use(
      getEnvReadMockHandler({ variables: { JELLYFIN_API_KEY: "secret" } }),
      getConfigReadMockHandler({ source: "categories: []\n" }),
    );

    renderAt("/settings#env");

    fireEvent.change(await screen.findByLabelText("JELLYFIN_API_KEY"), { target: { value: "typed" } });
    fireEvent.click(screen.getByRole("tab", { name: "Configuration" }));
    await waitFor(() => expect(document.querySelector(".cm-content")?.textContent).toContain("categories: []"));
    typeInEditor("# typed\n");
    fireEvent.click(screen.getByRole("tab", { name: "Environment" }));
    await act(() => new Promise(resolve => setTimeout(resolve, 50)));

    expect(screen.getByLabelText<HTMLInputElement>("JELLYFIN_API_KEY").value).toBe("typed");
    fireEvent.click(screen.getByRole("tab", { name: "Configuration" }));
    expect(document.querySelector(".cm-content")?.textContent).toContain("# typed");
    expect(calls("GET /api/env")).toBe(1);
    expect(calls("GET /api/config")).toBe(1);
  });

  it("read their file as the link hovered is followed while the hover's preload still reads", async () => {
    const read = heldRead();

    settingsPage();
    network.use(
      getStoreStatusMockHandler(async () => {
        await read.hold();

        return cloned;
      }),
    );

    const { queryClient, router } = unrenderedAt("/nowhere");

    await router.load();

    const preload = router.preloadRoute({ to: "/settings" });

    await read.asked();

    const navigation = router.navigate({ to: "/settings" });

    await read.release();
    await Promise.all([preload, navigation]);

    expect(queryClient.getQueryData(getEnvReadQueryKey())).toEqual({ variables: {} });
    expect(queryClient.getQueryData(getConfigReadQueryKey())).toEqual({ source: "" });
  });

  it("keep what is typed in .env.global as the page's reads are made again behind it", async () => {
    settingsPage();
    network.use(getEnvReadMockHandler({ variables: { JELLYFIN_API_KEY: "secret" } }));

    const router = renderAt("/settings#env");

    fireEvent.change(await screen.findByLabelText("JELLYFIN_API_KEY"), { target: { value: "typed" } });
    await act(() => router.invalidate());
    await act(() => new Promise(resolve => setTimeout(resolve, 50)));

    expect(screen.getByLabelText<HTMLInputElement>("JELLYFIN_API_KEY").value).toBe("typed");
  });

  it("read their file once as the page opens, whatever the page's other reads take", async () => {
    const calls = countCalls();
    const read = heldRead();

    settingsPage();
    network.use(
      getEnvReadMockHandler({ variables: { JELLYFIN_API_KEY: "secret" } }),
      getSelfUpdateStatusMockHandler(async () => {
        await read.hold();

        return { state: "ready", image: "ghcr.io/4thlabs/hangar:latest", run: null };
      }),
    );

    renderAt("/settings#env");
    await read.asked();
    // The files' reads end while Hangar's update is still read, the page not mounted yet.
    await waitFor(() => expect(calls("GET /api/config")).toBe(1));
    await act(() => new Promise(resolve => setTimeout(resolve, 50)));
    await read.release();

    expect(await screen.findByLabelText("JELLYFIN_API_KEY")).toBeDefined();
    await act(() => new Promise(resolve => setTimeout(resolve, 50)));
    expect(calls("GET /api/env")).toBe(1);
    expect(calls("GET /api/config")).toBe(1);
  });

  it("keep no copy of their file once the page is left, a save of .env.global running then included", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    onTestFinished(() => {
      vi.useRealTimers();
    });

    let answer: () => void = () => {};

    settingsPage();
    network.use(
      getEnvReadMockHandler({ variables: { JELLYFIN_API_KEY: "secret" } }),
      getConfigReadMockHandler({ source: "categories: []\n" }),
      getEnvSaveMockHandler(async () => {
        await new Promise<void>(resolve => (answer = resolve));

        return { variables: { JELLYFIN_API_KEY: "changed" } };
      }),
    );

    const router = renderAt("/settings#env");
    const { queryClient } = router.options.context;

    const kept = () =>
      [getEnvReadQueryKey(), getConfigReadQueryKey()].filter(key => queryClient.getQueryData(key) !== undefined);

    fireEvent.change(await screen.findByLabelText("JELLYFIN_API_KEY"), { target: { value: "changed" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(queryClient.isMutating()).toBe(1));
    await act(() => router.navigate({ to: "/$", params: { _splat: "nowhere" } }));
    await act(() => vi.advanceTimersByTimeAsync(0));

    expect(kept()).toEqual([]);

    answer();
    await waitFor(() => expect(queryClient.isMutating()).toBe(0));

    expect(kept()).toEqual([]);
  });

  it("show why their file cannot be read again as the page opens again at once, not its copy, and a Retry", async () => {
    let isDown = false;
    let source = "categories: []\n";

    /** `read`, or the store's refusal while it is down. */
    const unlessDown = <T,>(read: () => T) => {
      if (isDown) {
        throw problem(404, "the store is not cloned yet");
      }

      return read();
    };

    settingsPage();
    network.use(
      getEnvReadMockHandler(() => unlessDown(() => ({ variables: { OLD: "1" } }))),
      getConfigReadMockHandler(() => unlessDown(() => ({ source }))),
    );

    const router = renderAt("/settings#env");
    const { queryClient } = router.options.context;

    expect(await screen.findByLabelText("OLD")).toBeDefined();

    // At once: held by readers of the test's, which read nothing, so that the cache still has the last visit's reads
    // whatever its timers do, as on a return before their removal ran.
    const unholds = [getEnvReadQueryKey(), getConfigReadQueryKey()].map(queryKey =>
      new QueryObserver(queryClient, { queryKey, enabled: false, gcTime: 0 }).subscribe(() => {}),
    );

    await act(() => router.navigate({ to: "/$", params: { _splat: "nowhere" } }));
    expect(queryClient.getQueryData(getEnvReadQueryKey())).toBeDefined();

    isDown = true;
    await act(() => router.navigate({ to: "/settings", hash: "env" }));
    unholds.forEach(unhold => unhold());

    // The panel of a tab: the others stay mounted, hidden.
    const panel = (tab: string) => within(screen.getByRole("tabpanel", { name: tab }));

    expect(await panel("Environment").findByText("Could not show the environment")).toBeDefined();
    expect(panel("Environment").getByText("The store is not cloned yet.")).toBeDefined();
    expect(screen.queryByLabelText("OLD")).toBeNull();

    fireEvent.click(screen.getByRole("tab", { name: "Configuration" }));

    expect(await panel("Configuration").findByText("Could not show the configuration")).toBeDefined();
    expect(document.querySelector(".cm-content")).toBeNull();

    isDown = false;
    source = "categories: [pulled]\n";
    fireEvent.click(panel("Configuration").getByRole("button", { name: "Retry" }));

    await waitFor(() => expect(document.querySelector(".cm-content")?.textContent).toContain("categories: [pulled]"));
  });
});

describe("/settings#config", () => {
  it("takes no typing while a save runs", async () => {
    let answer: () => void = () => {};

    settingsPage();
    network.use(
      getConfigReadMockHandler({ source: "categories: []\n" }),
      getConfigSaveMockHandler(() => new Promise<void>(resolve => (answer = resolve))),
    );

    renderAt("/settings#config");

    await waitFor(() => expect(document.querySelector(".cm-content")?.textContent).toContain("categories: []"));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(document.querySelector(".cm-editor")?.closest("[inert]")).not.toBeNull());
    answer();
    await waitFor(() => expect(document.querySelector(".cm-editor")?.closest("[inert]")).toBeNull());
  });

  it("shows why hangar.yml was refused under the editor, and not in a toast", async () => {
    settingsPage();
    network.use(
      getConfigReadMockHandler({ source: "categories: []\n" }),
      getConfigSaveMockHandler(() => {
        throw problem(400, "invalid hangar.yml: categories[0].color: required");
      }),
    );

    renderAt("/settings#config");

    await waitFor(() => expect(document.querySelector(".cm-content")?.textContent).toContain("categories: []"));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    const refusal = await screen.findByText("Invalid hangar.yml: categories[0].color: required.");

    expect(refusal.tagName).toBe("PRE");
    expect(screen.getAllByText("Invalid hangar.yml: categories[0].color: required.")).toHaveLength(1);
  });

  it("retries a save of hangar.yml the server refused, with nothing changed", async () => {
    let isDown = true;
    const calls = countCalls();

    settingsPage();
    network.use(
      getConfigReadMockHandler({ source: "categories: []\n" }),
      getConfigSaveMockHandler(() => {
        if (isDown) {
          throw problem(500, "the disk is full");
        }
      }),
      // What a save makes stale, read again once it succeeds.
      getStoreAppsMockHandler(),
    );

    renderAt("/settings#config");

    await waitFor(() => expect(document.querySelector(".cm-content")?.textContent).toContain("categories: []"));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText("The disk is full.")).toBeDefined();

    isDown = false;
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    expect(await screen.findByText("The configuration was saved.")).toBeDefined();
    expect(calls("PUT /api/config")).toBe(2);
  });

  it("shows a code of hangar.yml's under the editor, until the file changes", async () => {
    settingsPage();
    network.use(
      getConfigReadMockHandler({ source: "categories: []\n" }),
      getConfigSaveMockHandler(() => {
        throw coded(400, {
          code: "config.invalid",
          params: { field: "categories[0].color", reason: "required" },
          message: "invalid hangar.yml: categories[0].color: required",
        });
      }),
    );

    renderAt("/settings#config");

    await waitFor(() => expect(document.querySelector(".cm-content")?.textContent).toContain("categories: []"));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    const refusal = await screen.findByRole("alert");

    expect(refusal.tagName).toBe("PRE");
    expect(refusal.textContent).toContain("categories[0].color");
  });
});

describe("/settings#jobs", () => {
  const check: JobRun = {
    id: 1,
    job: { kind: "image_check" },
    queue: "default",
    state: "failed",
    createdAt: "2026-11-26T12:17:00.000Z",
    startedAt: "2026-11-26T12:17:00.000Z",
    endedAt: "2026-11-26T12:17:01.000Z",
    error: { code: "docker.unavailable", message: "the Docker daemon could not be read. See the server's log." },
    result: null,
  };

  const update: JobRun = {
    ...check,
    id: 2,
    job: { kind: "auto_update" },
    state: "completed",
    error: null,
    result: { kind: "auto_update", params: { updated: ["gamma"], failed: [], skipped: ["alpha"] } },
  };

  /** The job of each row the table lists, in its order. */
  const rows = () =>
    screen
      .getAllByRole("row")
      .slice(1)
      .map(row => within(row).getAllByRole("cell")[0]?.textContent);

  afterEach(() => {
    vi.useRealTimers();
  });

  it("lists the runs, the newest first, and says why one failed and what one did", async () => {
    settingsPage();
    network.use(getJobsListMockHandler([update, check]));
    renderAt("/settings#jobs");

    await screen.findByText("Update of the apps");

    expect(rows()).toEqual(["Update of the apps", "Image check"]);
    expect(screen.getByText("Failed")).toBeDefined();
    expect(screen.getByText("The Docker daemon could not be read. See the server's log.")).toBeDefined();
    expect(screen.getByText("Updated: gamma.")).toBeDefined();
    expect(screen.getByText("Skipped, as another command held them: alpha.")).toBeDefined();
    // A run that ended cannot be canceled.
    expect(screen.queryByRole("button", { name: "Cancel the image check" })).toBeNull();
  });

  it("shows a run a cron asked for while no run waited or ran", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });

    let runs = [update];

    settingsPage();
    network.use(getJobsListMockHandler(() => runs));
    renderAt("/settings#jobs");

    await screen.findByText("Update of the apps");

    runs = [{ ...check, id: 3, state: "running", endedAt: null, error: null }, update];
    await act(() => vi.advanceTimersByTimeAsync(30_000));

    expect(await screen.findByText("Running")).toBeDefined();
  });

  it("names a backup by its app, in the queue of the backups", async () => {
    const backup: JobRun = {
      ...check,
      id: 4,
      job: { kind: "backup", params: { app: "alpha" } },
      queue: "backups",
      state: "running",
      endedAt: null,
      error: null,
    };

    settingsPage();
    network.use(getJobsListMockHandler([backup]));
    renderAt("/settings#jobs");

    expect(await screen.findByText("Backup of alpha")).toBeDefined();
    expect(screen.getByText("backups")).toBeDefined();
    expect(screen.getByRole("button", { name: "Run the backup of alpha again" })).toBeDefined();
    expect(screen.getByRole("button", { name: "Cancel the backup of alpha" })).toBeDefined();
  });

  it("names a job it does not know as the server does", async () => {
    const newer = { ...check, job: { kind: "prune" } } as unknown as JobRun;

    settingsPage();
    network.use(getJobsListMockHandler([newer]));
    renderAt("/settings#jobs");

    expect(await screen.findByText("prune")).toBeDefined();
    expect(screen.getByRole("button", { name: "Run the prune again" })).toBeDefined();
  });

  it("reads the runs again once a job is asked for again, then once a run is canceled", async () => {
    // The card's polling stands still: what it shows next comes from its own reads.
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });

    let runs = [update, check];
    const waiting: JobRun = { ...check, id: 3, state: "waiting", startedAt: null, endedAt: null, error: null };

    const asked: string[] = [];

    settingsPage();
    network.use(
      getJobsListMockHandler(() => runs),
      getJobsRunMockHandler(({ params }) => {
        asked.push(`run ${params.id}`);
        runs = [waiting, ...runs];

        return waiting;
      }),
      getJobsCancelMockHandler(({ params }) => {
        asked.push(`cancel ${params.id}`);
        runs = runs.map(run => (run.id === 3 ? { ...run, state: "canceled" } : run));

        return { ...waiting, state: "canceled" };
      }),
    );

    renderAt("/settings#jobs");

    fireEvent.click(await screen.findByRole("button", { name: "Run the image check again" }));

    expect(await screen.findByText("Image check waits its turn.")).toBeDefined();
    expect(await screen.findByText("Waiting")).toBeDefined();
    expect(rows()).toEqual(["Image check", "Update of the apps", "Image check"]);

    fireEvent.click(screen.getByRole("button", { name: "Cancel the image check" }));

    expect(await screen.findByText("Image check stops.")).toBeDefined();
    expect(await screen.findByText("Canceled")).toBeDefined();
    expect(asked).toEqual(["run 1", "cancel 3"]);
  });

  it("says why a cancel was refused, and reads the runs again", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });

    let runs: JobRun[] = [{ ...update, state: "running", endedAt: null, result: null }];

    settingsPage();
    network.use(
      getJobsListMockHandler(() => runs),
      getJobsCancelMockHandler(() => {
        runs = [update];

        throw coded(409, { code: "jobs.ended", params: { run: 2 }, message: "the run 2 of a job has ended already" });
      }),
    );

    renderAt("/settings#jobs");

    fireEvent.click(await screen.findByRole("button", { name: "Cancel the update of the apps" }));

    expect(await screen.findByText("This run of a job has ended already.")).toBeDefined();
    expect(await screen.findByText("Completed")).toBeDefined();
    expect(screen.queryByRole("button", { name: "Cancel the update of the apps" })).toBeNull();
  });
});

describe("/settings#hangar", () => {
  const ready: SelfUpdateView = { state: "ready", image: "ghcr.io/4thlabs/hangar:latest", run: null };

  /** The relay runs, read from the server it started on. */
  const inProgress: SelfUpdateView = {
    state: "unavailable",
    reason: "in_progress",
    run: { outcome: null, createdThisServer: false },
  };

  /** The relay ended as `outcome`, read from a server it created, or not. */
  function ended(outcome: SelfUpdateOutcome, createdThisServer: boolean): SelfUpdateView {
    return { ...ready, run: { outcome, createdThisServer } };
  }

  /**
   * A server whose update the page starts, its state `status()` then: Hangar's image is ready until the start, which
   * makes it run. The clock is the fake timers', which go on with the real one too.
   */
  function updatable(status: () => SelfUpdateView) {
    let started = false;

    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date", "performance"], shouldAdvanceTime: true });
    onTestFinished(() => void vi.useRealTimers());
    settingsPage();
    network.use(
      getSelfUpdateStatusMockHandler(() => (started ? status() : ready)),
      getSelfUpdateStartMockHandler(() => {
        started = true;

        return { image: "ghcr.io/4thlabs/hangar:latest" };
      }),
    );
  }

  /** Confirms an update of Hangar on its card. */
  async function startUpdate() {
    fireEvent.click(await screen.findByRole("button", { name: "Update Hangar" }));
    fireEvent.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Update" }));
  }

  it("starts the update once confirmed, waits in a toast, and says Hangar is up to date when nothing restarted", async () => {
    const calls = countCalls();
    let status: SelfUpdateView = inProgress;

    updatable(() => status);
    renderAt("/settings#hangar");

    expect(await screen.findByDisplayValue("ghcr.io/4thlabs/hangar:latest")).toBeDefined();
    fireEvent.click(screen.getByRole("button", { name: "Update Hangar" }));
    expect(calls("POST /api/self-update")).toBe(0);

    fireEvent.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Update" }));

    expect(await screen.findByText("Updating Hangar…")).toBeDefined();
    expect(await screen.findByText("An update of Hangar is already running.")).toBeDefined();
    expect(calls("POST /api/self-update")).toBe(1);
    expect(screen.getByRole("button", { name: "Update Hangar" })).toHaveProperty("disabled", true);

    status = ended("succeeded", false);
    await act(() => vi.advanceTimersByTimeAsync(2000));

    expect(await screen.findByText("Hangar is up to date")).toBeDefined();
    expect(screen.getByText("The registry has no newer image under its tag: nothing was restarted.")).toBeDefined();
    expect(screen.queryByText("Updating Hangar…")).toBeNull();
    expect(screen.getByRole("button", { name: "Update Hangar" })).toHaveProperty("disabled", false);
    expect(calls("GET /api/health")).toBe(0);
  });

  it("starts the update with its POST alone, whatever the health answers", async () => {
    const calls = countCalls();

    updatable(() => inProgress);
    network.use(getHealthCheckMockHandler(() => new Promise<never>(() => {})));
    renderAt("/settings#hangar");
    await startUpdate();

    expect(await screen.findByText("Updating Hangar…")).toBeDefined();
    expect(calls("POST /api/self-update")).toBe(1);
    expect(calls("GET /api/health")).toBe(0);
  });

  it("keeps its card when the wait reads a reason of a server of another version, which the card has no words for", async () => {
    updatable(() => inProgress);
    renderAt("/settings#hangar");
    await startUpdate();
    expect(await screen.findByText("Updating Hangar…")).toBeDefined();
    await waitFor(() => expect(screen.getByText("An update of Hangar is already running.")).toBeDefined());

    network.use(
      getSelfUpdateStatusMockHandler(() => {
        throw HttpResponse.json({
          state: "unavailable",
          reason: "paused",
          run: { outcome: null, createdThisServer: false },
        });
      }),
    );

    await act(() => vi.advanceTimersByTimeAsync(2000));

    expect(screen.getByText("An update of Hangar is already running.")).toBeDefined();

    network.use(getSelfUpdateStatusMockHandler(ended("succeeded", false)));
    await act(() => vi.advanceTimersByTimeAsync(2000));

    expect(await screen.findByText("Hangar is up to date")).toBeDefined();
    expect(screen.getByDisplayValue("ghcr.io/4thlabs/hangar:latest")).toBeDefined();
  });

  it("reloads the page once the server the update created answers, keeping when for the page it loads", async () => {
    const reload = vi.spyOn(window.location, "reload").mockImplementation(() => {});
    let status: SelfUpdateView = inProgress;

    onTestFinished(() => {
      reload.mockRestore();
      sessionStorage.clear();
    });

    updatable(() => status);
    renderAt("/settings#hangar");
    await startUpdate();
    expect(await screen.findByText("Updating Hangar…")).toBeDefined();

    status = { ...inProgress, run: { outcome: null, createdThisServer: true } };
    await act(() => vi.advanceTimersByTimeAsync(2000));

    await waitFor(() => expect(reload).toHaveBeenCalledOnce());
    // When the page reloaded, which the page it loads takes for the reload of an update within the wait's minute.
    expect(Date.now() - Number(sessionStorage.getItem("hangar.updated"))).toBeLessThan(1000);
  });

  it("says how the update ended in a new toast when its spinner was closed", async () => {
    let status: SelfUpdateView = inProgress;

    updatable(() => status);
    renderAt("/settings#hangar");
    await startUpdate();

    const spinner = (await screen.findByText("Updating Hangar…")).closest<HTMLElement>("[data-slot=toast]")!;

    // Base UI hides the close button from the tree, and its name with it, until the toast is hovered or focused.
    fireEvent.click(spinner.querySelector("[data-slot=toast-close]")!);
    await waitFor(() => expect(screen.queryByText("Updating Hangar…")).toBeNull());

    status = ended("failed", false);
    await act(() => vi.advanceTimersByTimeAsync(2000));

    expect(await screen.findByText("Update failed")).toBeDefined();
    expect(screen.getByText("Hangar runs as before. docker logs hangar-self-update tells why.")).toBeDefined();
  });

  it("says once, after the reload that followed an update, that Hangar was updated, reading nothing for it", async () => {
    const calls = countCalls();

    sessionStorage.setItem("hangar.updated", String(Date.now()));
    settingsPage();
    renderAt("/settings#hangar");

    expect(await screen.findByText("Hangar was updated")).toBeDefined();
    expect(sessionStorage.getItem("hangar.updated")).toBeNull();
    expect(await screen.findByDisplayValue("ghcr.io/4thlabs/hangar:latest")).toBeDefined();
    // The card's own read alone, and no read of the health.
    expect(calls("GET /api/self-update")).toBe(1);
    expect(calls("GET /api/health")).toBe(0);

    cleanup();
    renderAt("/settings#hangar");

    expect(await screen.findByDisplayValue("ghcr.io/4thlabs/hangar:latest")).toBeDefined();
    expect(screen.queryByText("Hangar was updated")).toBeNull();
  });

  it("reads the card again every 2 seconds after the reload while the relay still exits, and stops once it ended", async () => {
    const calls = countCalls();
    let status: SelfUpdateView = { ...inProgress, run: { outcome: null, createdThisServer: true } };

    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    onTestFinished(() => void vi.useRealTimers());
    sessionStorage.setItem("hangar.updated", String(Date.now()));
    settingsPage();
    network.use(getSelfUpdateStatusMockHandler(() => status));
    renderAt("/settings#hangar");

    expect(await screen.findByText("Hangar was updated")).toBeDefined();
    expect(await screen.findByText("An update of Hangar is already running.")).toBeDefined();
    expect(screen.getByRole("button", { name: "Update Hangar" })).toHaveProperty("disabled", true);

    status = ended("succeeded", true);
    await act(() => vi.advanceTimersByTimeAsync(2000));

    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Update Hangar" })).toHaveProperty("disabled", false),
    );

    expect(calls("GET /api/self-update")).toBe(2);

    await act(() => vi.advanceTimersByTimeAsync(10_000));

    expect(calls("GET /api/self-update")).toBe(2);
  });

  it("says nothing for a key older than the wait's minute: the reload landed elsewhere, Hangar loads later", async () => {
    sessionStorage.setItem("hangar.updated", String(Date.now() - 61_000));
    settingsPage();
    renderAt("/settings#hangar");

    expect(await screen.findByDisplayValue("ghcr.io/4thlabs/hangar:latest")).toBeDefined();
    expect(sessionStorage.getItem("hangar.updated")).toBeNull();
    expect(screen.queryByText("Hangar was updated")).toBeNull();
  });

  it("says there was no end after a minute, with a Reload, whatever it saw last", async () => {
    const reload = vi.spyOn(window.location, "reload").mockImplementation(() => {});

    onTestFinished(() => reload.mockRestore());
    updatable(() => inProgress);
    renderAt("/settings#hangar");
    await startUpdate();
    expect(await screen.findByText("Updating Hangar…")).toBeDefined();

    await act(() => vi.advanceTimersByTimeAsync(60_000));

    expect(await screen.findByText("No end after a minute")).toBeDefined();
    expect(screen.getByText("docker logs hangar-self-update tells why.")).toBeDefined();
    fireEvent.click(screen.getByRole("button", { name: "Reload" }));
    expect(reload).toHaveBeenCalledOnce();
  });

  it("says why Hangar cannot update itself, and offers no update", async () => {
    settingsPage();
    network.use(getSelfUpdateStatusMockHandler({ state: "unavailable", reason: "no_compose", run: null }));
    renderAt("/settings#hangar");

    expect(await screen.findByText("Hangar was not started with Docker Compose.")).toBeDefined();
    expect(screen.getByLabelText<HTMLInputElement>("Image").value).toBe("—");
    expect(screen.getByRole("button", { name: "Update Hangar" })).toHaveProperty("disabled", true);
  });

  it("says why a start was refused", async () => {
    settingsPage();
    network.use(
      getSelfUpdateStartMockHandler(() => {
        throw coded(409, { code: "self_update.in_progress", message: "an update of Hangar is already running" });
      }),
    );

    renderAt("/settings#hangar");

    fireEvent.click(await screen.findByRole("button", { name: "Update Hangar" }));
    fireEvent.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Update" }));

    expect(await screen.findByText("Launch failed")).toBeDefined();
    expect(screen.getAllByText("An update of Hangar is already running.").length).toBeGreaterThan(0);
  });
});
