import { EditorView } from "@codemirror/view";
import { QueryObserver, type QueryClient } from "@tanstack/react-query";
import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  getAuthSessionQueryKey,
  getDockerProjectQueryKey,
  getEditorFilesQueryKey,
  getEditorReadQueryKey,
  getStoreAppsQueryKey,
  type AppFile,
  type AppFileList,
  type FileSource,
  type ProjectDetail,
  type StatsFrame,
} from "#libs/api";
import {
  getAuthLogoutMockHandler,
  getDockerProjectMockHandler,
  getEditorCreateMockHandler,
  getEditorFilesMockHandler,
  getEditorReadMockHandler,
  getEditorWriteMockHandler,
  getStoreAppsMockHandler,
} from "#libs/api/mock";
import { coded, countCalls, feed, followFeed, network, problem, versioned } from "#mock/network.ts";
import { heldRead, leavingFor, renderAt, renderInBrowserAt, tell, unrenderedAt } from "#mock/page.tsx";
import { pendingsAdded } from "#mock/pendings-added.ts";
import { mayLeave } from "#modules/common/helpers/may-leave.ts";

const alpha: AppFileList = {
  app: { id: "alpha", name: "Alpha", icon: null, installed: true, swarmReady: false, url: null },
  files: ["compose.yml", "config/settings.yml"],
};

/** The files of alpha, by path: its compose file and its settings. */
const files: Record<string, string> = {
  "compose.yml": "services:\n  alpha: {}\n",
  "config/settings.yml": "level: debug\n",
};

/** Alpha as Docker runs it: its service `web`, one container of two running. */
const running: ProjectDetail = {
  summary: {
    name: "alpha",
    icon: null,
    category: null,
    status: "partial",
    serviceCount: 1,
    runningCount: 1,
    unhealthyCount: 0,
    containerIds: ["a".repeat(64), "b".repeat(64)],
    updateAvailable: false,
  },
  services: [
    {
      name: "web",
      status: "partial",
      runningCount: 1,
      unhealthyCount: 0,
      containers: [container("a", 1, "running"), container("b", 2, "exited")],
    },
  ],
};

/** Alpha installed but never started: Docker has no container of it. */
const neverStarted: ProjectDetail = {
  summary: { ...running.summary, status: "stopped", serviceCount: 0, runningCount: 0, containerIds: [] },
  services: [],
};

/** The container `replica` of alpha's `web`, its id `letter` 64 times, in `state`. */
function container(
  letter: string,
  replica: number,
  state: "running" | "exited",
): ProjectDetail["services"][number]["containers"][number] {
  return {
    id: letter.repeat(64),
    name: `alpha-web-${replica}`,
    service: "web",
    replica,
    image: "nginx:alpine",
    state,
    health: null,
    restartCount: 0,
    ports: [],
  };
}

/** The `path` a call to a file of the editor names in its query. */
function pathOf(request: Request): string {
  return new URL(request.url).searchParams.get("path") ?? "";
}

type EditorOptions = {
  list?: AppFileList;
  sources?: Record<string, string>;
  /** What Docker answers of alpha, or the problem it throws. */
  docker?: () => ProjectDetail;
};

/**
 * What alpha's editor reads: its file list, `list`, each of `sources`, by path, alpha as `docker` answers it, and the
 * usage of the containers, a feed the test sends on.
 */
function editor({ list = alpha, sources = files, docker = () => running }: EditorOptions = {}) {
  const stats = feed<StatsFrame>("/api/docker/stats");

  network.use(
    getDockerProjectMockHandler(() => versioned(docker())),
    stats.handler,
    getEditorFilesMockHandler(list),
    getEditorReadMockHandler(({ request }): AppFile => {
      const path = pathOf(request);
      const source = sources[path];

      if (source === undefined) {
        throw problem(404, `the app alpha has no file ${path}`);
      }

      return { path, source };
    }),
  );

  return { stats };
}

/** The server's answer for alpha when it is not installed: a 404 of the code `docker.unknown_project`. */
const notInstalled = () =>
  coded(404, { code: "docker.unknown_project", params: { project: "alpha" }, message: "no app alpha is installed" });

/** The text of the line of the open file that starts with `start`, its mark included, without its indent. */
function lineOf(start: string): string {
  const lines = Array.from(document.querySelectorAll(".cm-line"), line => line.textContent?.trim() ?? "");

  return lines.find(line => line.startsWith(start)) ?? "";
}

/** The panel of the app's services. */
const servicesPanel = async () => within(await screen.findByRole("region", { name: "The app's services" }));

/** The text of the open file. */
const editorText = () => document.querySelector(".cm-content")?.textContent ?? "";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

/** Types `text` at the start of the open file, as the user would. */
function typeInEditor(text: string) {
  const element = document.querySelector<HTMLElement>(".cm-editor");
  const view = element && EditorView.findFromDOM(element);

  expect(view).toBeTruthy();
  act(() => view?.dispatch({ changes: { from: 0, insert: text } }));
}

/** Whether the page asks before a reload or a closed tab: whether it cancels a `beforeunload`. */
function asksBeforeUnload(): boolean {
  const event = new Event("beforeunload", { cancelable: true });

  window.dispatchEvent(event);

  return event.defaultPrevented;
}

/** A task later: what a promise the page did not await, as a read, has started by then. */
function nextTask(): Promise<void> {
  return new Promise(resolve => setTimeout(resolve, 0));
}

/**
 * Opens alpha's editor, leaves it, and opens it again on a read of its compose file that fails: a task later at least,
 * as from any other page, or at once, while the cache still holds the read of the last visit.
 */
async function reopenOnFailedRead({ isBackAtOnce }: { isBackAtOnce: boolean }) {
  let isDown = false;

  editor();
  network.use(
    getEditorReadMockHandler(({ request }): AppFile => {
      if (isDown) {
        throw problem(400, "compose.yml leads outside the app alpha");
      }

      return { path: pathOf(request), source: files["compose.yml"]! };
    }),
  );

  const router = renderAt("/store/alpha/edit");
  const { queryClient } = router.options.context;
  const composeKey = getEditorReadQueryKey("alpha", { path: "compose.yml" });

  await waitFor(() => expect(editorText()).toContain("alpha: {}"));

  // At once: held by a reader of the test's, which reads nothing, so that the cache still has the last visit's read
  // whatever its timers do, as on a return before its removal ran.
  const unhold = isBackAtOnce
    ? new QueryObserver(queryClient, { queryKey: composeKey, enabled: false, gcTime: 0 }).subscribe(() => {})
    : () => {};

  await act(() => router.navigate({ to: "/$", params: { _splat: "nowhere" } }));

  if (isBackAtOnce) {
    expect(queryClient.getQueryData(composeKey)).toBeDefined();
  } else {
    await act(nextTask);
  }

  isDown = true;
  await act(() => router.navigate({ to: "/store/$id/edit", params: { id: "alpha" } }));
  unhold();
}

/** That the editor says why its app cannot be edited, and shows no file to save. */
async function expectCannotBeEdited() {
  expect(await screen.findByText("This app cannot be edited here")).toBeDefined();
  expect(document.querySelector(".cm-content")).toBeNull();
  expect(screen.queryByRole("button", { name: "Save" })).toBeNull();
}

/** A read the server never answers. */
const never = <T,>() => new Promise<T>(() => {});

/**
 * A handler's answer: a 503 to the loader's read, which tries once, then `read` to the page's own, which reads again
 * as it mounts. The editor's frame shows while that read runs.
 */
function failingOnce<T>(read: () => T | Promise<T>): () => T | Promise<T> {
  let reads = 0;

  return () => {
    reads += 1;

    if (reads === 1) {
      throw problem(503, "the store is busy");
    }

    return read();
  };
}

/** The reads of alpha's files, each held but compose.yml's until the test answers it by its path. */
function heldReads(sources: Record<string, string> = files) {
  const held = new Map<string, () => void>();

  network.use(
    getEditorReadMockHandler(async ({ request }): Promise<AppFile> => {
      const path = pathOf(request);

      if (path !== "compose.yml") {
        await new Promise<void>(resolve => held.set(path, resolve));
      }

      const source = sources[path];

      if (source === undefined) {
        throw new Error(`no source set up for ${path}`);
      }

      return { path, source };
    }),
  );

  return {
    /** Answers the read of `path`, once the page sent it. */
    answer: async (path: string) => {
      await waitFor(() => expect(held.has(path)).toBe(true));
      act(() => held.get(path)?.());
    },
  };
}

/**
 * The row of the file `name` in the tree, its unsaved mark in its name or not: the last button of that name, after the
 * toggle that names the open file on a phone.
 */
function fileRow(name: string): HTMLElement {
  const row = screen.getAllByRole("button", { name: new RegExp(`^${name.replaceAll(".", "\\.")}( |$)`) }).at(-1);

  if (!row) {
    throw new Error(`no row of ${name}`);
  }

  return row;
}

/** Whether the tree marks the file `name` as unsaved. */
const isUnsaved = (name: string) => within(fileRow(name)).queryByLabelText("unsaved changes") !== null;

/** The places that wait on the page, by their loader's words, each with its classes. */
function pendingPlaces(): { label: string; classes: string[] }[] {
  return Array.from(document.querySelectorAll("[data-slot=pending]"), place => ({
    label: place.textContent ?? "",
    classes: [...place.classList],
  }));
}

/** The spinners shown outside a `Pending`, which a wait must not show. */
const bareSpinners = () =>
  Array.from(document.querySelectorAll("[data-slot=spinner]")).filter(
    spinner => !spinner.closest("[data-slot=pending]"),
  );

/** The dialog that asks before leaving the editor. */
const leaveDialog = () => screen.findByRole("alertdialog");

/** The editor's element, CodeMirror's view: the same for the page's life. */
function shownView(): Element {
  const view = document.querySelector(".cm-editor");

  if (!view) {
    throw new Error("no editor shown");
  }

  return view;
}

/** The line of the open file the cursor is on, without its indent. */
const cursorLine = () => document.querySelector(".cm-activeLine")?.textContent?.trim() ?? "";

/** Whether alpha as Docker runs it is read or being read. */
function dockerRead(queryClient: QueryClient) {
  const state = queryClient.getQueryState(getDockerProjectQueryKey("alpha"));

  return state?.status === "success" || state?.fetchStatus === "fetching";
}

describe("/store/$id/edit, its loader", () => {
  it("reads its files and its compose.yml before the page renders, and starts the app as Docker runs it", async () => {
    const calls = countCalls();

    editor();

    const { queryClient, router } = unrenderedAt("/store/alpha/edit");

    await router.load();

    // In the cache once the navigation's load is done: the page opens on them.
    expect(queryClient.getQueryData(getEditorFilesQueryKey("alpha"))).toEqual(alpha);
    expect(queryClient.getQueryData(getEditorReadQueryKey("alpha", { path: "compose.yml" }))).toEqual({
      path: "compose.yml",
      source: files["compose.yml"],
    });

    expect(dockerRead(queryClient)).toBe(true);
    await waitFor(() => expect(calls("GET /api/docker/apps/alpha")).toBe(1));
    expect(calls("GET /api/store/apps/alpha/files")).toBe(1);
    expect(calls("GET /api/store/apps/alpha/file")).toBe(1);
  });

  it("keeps the page it leaves until its files are read, then opens on compose.yml, with no wait", async () => {
    const read = heldRead();

    editor();
    network.use(
      getEditorFilesMockHandler(async () => {
        await read.hold();

        return alpha;
      }),
    );

    const page = await leavingFor("/store/alpha/edit");

    await read.asked();
    expect(page.isLeftShown()).toBe(true);
    expect(screen.queryByRole("navigation", { name: "The app's files" })).toBeNull();

    await read.release();

    expect(await screen.findByRole("navigation", { name: "The app's files" })).toBeDefined();
    expect(editorText()).toContain("alpha: {}");
    // Docker's read, started and not awaited, came while the files were held.
    expect(page.pendings()).toEqual([]);
  });

  it("reads its files once as it opens, whatever its compose.yml's read takes", async () => {
    const calls = countCalls();
    const read = heldRead();

    editor();
    network.use(
      getEditorReadMockHandler(async ({ request }): Promise<AppFile> => {
        await read.hold();

        return { path: pathOf(request), source: files["compose.yml"]! };
      }),
    );

    renderAt("/store/alpha/edit");
    await read.asked();
    // The list of its files read, and its compose.yml still read, the editor not mounted yet.
    await waitFor(() => expect(calls("GET /api/store/apps/alpha/files")).toBe(1));
    await act(() => new Promise(resolve => setTimeout(resolve, 50)));
    await read.release();

    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    await act(() => new Promise(resolve => setTimeout(resolve, 50)));
    expect(calls("GET /api/store/apps/alpha/files")).toBe(1);
  });

  it("reads its files anew at each opening, never from the cache", async () => {
    const calls = countCalls();

    editor();

    const router = renderAt("/store/alpha/edit");

    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    await act(() => router.navigate({ to: "/$", params: { _splat: "nowhere" } }));
    await act(() => router.navigate({ to: "/store/$id/edit", params: { id: "alpha" } }));
    await waitFor(() => expect(editorText()).toContain("alpha: {}"));

    expect(calls("GET /api/store/apps/alpha/files")).toBe(2);
    expect(calls("GET /api/store/apps/alpha/file")).toBe(2);
  });

  it("starts the read of the app as Docker runs it as its link is preloaded, and not its files", async () => {
    const calls = countCalls();

    editor();

    const { queryClient, router } = unrenderedAt("/");

    await router.preloadRoute({ to: "/store/$id/edit", params: { id: "alpha" } });

    // Read anew as the editor opens, not on a hover: a sync or an install may change them meanwhile.
    expect(queryClient.getQueryData(getEditorFilesQueryKey("alpha"))).toBeUndefined();
    expect(dockerRead(queryClient)).toBe(true);
    await waitFor(() => expect(calls("GET /api/docker/apps/alpha")).toBe(1));
    await nextTask();
    expect(calls("GET /api/store/apps/alpha/files")).toBe(0);
    expect(calls("GET /api/store/apps/alpha/file")).toBe(0);
  });

  it("reads the store's apps on a hover only when the cache has none, or a change made them stale", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });

    const calls = countCalls();

    editor();
    network.use(getStoreAppsMockHandler({ apps: [alpha.app], counts: { installed: 1, available: 0 } }));

    const { queryClient, router } = unrenderedAt("/nowhere");

    await router.load();
    await router.preloadRoute({ to: "/store/$id/edit", params: { id: "alpha" } });
    await waitFor(() => expect(calls("GET /api/store/apps")).toBe(1));
    // Past the client's 15 seconds.
    await vi.advanceTimersByTimeAsync(16_000);
    await router.preloadRoute({ to: "/store/$id/edit", params: { id: "alpha" } });
    await nextTask();

    expect(calls("GET /api/store/apps")).toBe(1);

    await queryClient.invalidateQueries({ queryKey: getStoreAppsQueryKey() });
    await router.preloadRoute({ to: "/store/$id/edit", params: { id: "alpha" } });

    await waitFor(() => expect(calls("GET /api/store/apps")).toBe(2));
  });

  it("opens on its files read as the link hovered first is followed, not on the preload's page", async () => {
    editor();

    const { queryClient, router } = unrenderedAt("/nowhere");

    await router.load();
    await router.preloadRoute({ to: "/store/$id/edit", params: { id: "alpha" } });
    await router.navigate({ to: "/store/$id/edit", params: { id: "alpha" } });

    expect(queryClient.getQueryData(getEditorFilesQueryKey("alpha"))).toEqual(alpha);
    expect(queryClient.getQueryState(getEditorReadQueryKey("alpha", { path: "compose.yml" }))?.status).toBe("success");
  });

  it("reads the app as Docker runs it as its link is hovered, and not again as the page shows its services", async () => {
    const calls = countCalls();

    editor();
    network.use(getStoreAppsMockHandler({ apps: [alpha.app], counts: { installed: 1, available: 0 } }));
    renderAt("/store");

    const link = await screen.findByRole("link", { name: "Edit Alpha" });

    fireEvent.mouseEnter(link);
    await waitFor(() => expect(calls("GET /api/docker/apps/alpha")).toBe(1));
    fireEvent.click(link);

    expect(await (await servicesPanel()).findByRole("button", { name: /web/ })).toBeDefined();
    await nextTask();
    expect(calls("GET /api/docker/apps/alpha")).toBe(1);
  });
});

describe("/store/$id/edit, its reads again after its loader's failed", () => {
  it("shows its frame at once, each wait a Pending of its size, and no spinner", async () => {
    editor();
    network.use(
      getEditorFilesMockHandler(failingOnce(() => never<AppFileList>())),
      getEditorReadMockHandler(failingOnce(() => never<AppFile>())),
      getDockerProjectMockHandler(() => never<ReturnType<typeof versioned<ProjectDetail>>>()),
    );

    renderAt("/store/alpha/edit");

    expect(await screen.findByRole("navigation", { name: "The app's files" })).toBeDefined();
    expect(screen.getByRole("heading", { name: "alpha" })).toBeDefined();
    expect(screen.getByRole("region", { name: "The app's services" })).toBeDefined();
    expect(screen.getByText("compose.yml", { selector: "p" })).toBeDefined();
    expect(screen.getByRole("button", { name: "Save" }).hasAttribute("disabled")).toBe(true);
    expect(screen.getByRole("button", { name: "New file" }).hasAttribute("disabled")).toBe(true);
    expect(pendingPlaces()).toEqual([
      { label: "Reading the files…", classes: expect.arrayContaining(["h-7"]) },
      {
        label: "Reading compose.yml…",
        classes: expect.arrayContaining(["h-[65vh]", "rounded-lg", "border", "border-input"]),
      },
      { label: "Reading Docker…", classes: expect.arrayContaining(["h-7"]) },
    ]);

    expect(bareSpinners()).toEqual([]);
  });

  it("shows the still bars of its files, its editor's box and its services past the router's delay", async () => {
    editor();
    network.use(
      getEditorFilesMockHandler(failingOnce(() => never<AppFileList>())),
      getEditorReadMockHandler(failingOnce(() => never<AppFile>())),
      getDockerProjectMockHandler(() => never<ReturnType<typeof versioned<ProjectDetail>>>()),
    );

    renderAt("/store/alpha/edit");

    await screen.findByRole("navigation", { name: "The app's files" });

    // jsdom applies no CSS, so this checks the style: each bar waits the router's `defaultPendingMs` unseen.
    const places = Array.from(document.querySelectorAll("[data-slot=pending]"), place => ({
      label: place.querySelector("[role=status]")?.textContent,
      delay: place.querySelector<HTMLElement>("[aria-hidden=true]")?.style.animationDelay,
    }));

    expect(places).toEqual([
      { label: "Reading the files…", delay: "1000ms" },
      { label: "Reading compose.yml…", delay: "1000ms" },
      { label: "Reading Docker…", delay: "1000ms" },
    ]);
  });

  it("keeps the services panel mounted as the editor opens in its frame", async () => {
    let answer: (list: AppFileList) => void = () => {};

    editor();
    network.use(getEditorFilesMockHandler(failingOnce(() => new Promise<AppFileList>(resolve => (answer = resolve)))));
    renderAt("/store/alpha/edit");

    const panel = await screen.findByRole("region", { name: "The app's services" });

    await within(panel).findByRole("button", { name: /web/ });
    act(() => answer(alpha));
    await waitFor(() => expect(editorText()).toContain("alpha: {}"));

    expect(screen.getByRole("region", { name: "The app's services" })).toBe(panel);
  });

  it("keeps the file tree opened on a phone, and its focus, as the files come", async () => {
    let answer: (list: AppFileList) => void = () => {};

    editor();
    network.use(getEditorFilesMockHandler(failingOnce(() => new Promise<AppFileList>(resolve => (answer = resolve)))));
    renderAt("/store/alpha/edit");

    // The toggle that names the open file below `md`.
    const opened = await screen.findByRole("button", { name: "compose.yml", expanded: false });

    fireEvent.click(opened);
    opened.focus();
    act(() => answer(alpha));
    await screen.findByRole("button", { name: "settings.yml" });

    expect(screen.getByRole("button", { name: "compose.yml", expanded: true })).toBe(opened);
    expect(document.activeElement).toBe(opened);
  });

  it("titles the page with the app's name the cache holds of the store's apps", async () => {
    editor();
    network.use(
      getStoreAppsMockHandler({ apps: [alpha.app], counts: { installed: 1, available: 0 } }),
      getEditorFilesMockHandler(failingOnce(() => never<AppFileList>())),
    );

    renderAt("/store/alpha/edit");

    expect(await screen.findByRole("heading", { name: "Alpha" })).toBeDefined();
    await waitFor(() => expect(document.title).toBe("Alpha | Hangar"));
  });

  it("titles the page with the app's id while no read says its name", async () => {
    editor();
    network.use(getEditorFilesMockHandler(failingOnce(() => never<AppFileList>())));

    const { queryClient } = renderAt("/store/alpha/edit").options.context;

    expect(await screen.findByRole("heading", { name: "alpha" })).toBeDefined();
    // The store's apps read, and alpha not among them.
    await waitFor(() => expect(queryClient.getQueryState(getStoreAppsQueryKey())?.status).toBe("success"));
    expect(screen.getByRole("heading", { name: "alpha" })).toBeDefined();
    expect(document.title).toBe("alpha | Hangar");
  });

  it("keeps the file shown, inert and in the same view, while another file is read, and commits no box", async () => {
    editor();

    const reads = heldReads();

    renderAt("/store/alpha/edit");
    await waitFor(() => expect(editorText()).toContain("alpha: {}"));

    const view = shownView();
    const observer = new MutationObserver(() => {});
    // There, empty, before the wait: a live region tells what changes in it.
    const [status, ...others] = document.querySelectorAll("p[role=status].sr-only");

    expect(others).toEqual([]);
    expect(status?.textContent).toBe("");

    observer.observe(document.body, { childList: true, subtree: true });
    fireEvent.click(screen.getByRole("button", { name: "settings.yml" }));
    await waitFor(() => expect(view.closest("[inert]")).not.toBeNull());

    // The file shown, its path above it, Save disabled, and dimmed past the router's delay: jsdom applies no CSS.
    expect(editorText()).toContain("alpha: {}");
    expect(screen.getByText("compose.yml", { selector: "p" })).toBeDefined();
    expect(screen.getByRole("button", { name: "Save" }).hasAttribute("disabled")).toBe(true);
    // With its opacity alone, past the router's delay: no transform, which would move CodeMirror's fixed tooltips.
    expect([...(view.closest("[inert]")?.classList ?? [])]).toEqual(
      expect.arrayContaining(["opacity-50", "transition-opacity"]),
    );

    expect(view.closest<HTMLElement>("[inert]")?.style.transitionDelay).toBe("1000ms");

    expect(view.closest("[inert]")?.className).not.toMatch(/animate-|fill-mode/);
    // Out of the accessibility tree, the view is told as read, by a status line that shows nothing.
    expect(screen.getByText("Reading config/settings.yml…")).toBe(status);

    await reads.answer("config/settings.yml");
    await waitFor(() => expect(editorText()).toContain("level: debug"));

    expect(shownView()).toBe(view);
    expect(view.closest("[inert]")).toBeNull();
    expect(status?.textContent).toBe("");
    expect(screen.getByText("config/settings.yml", { selector: "p" })).toBeDefined();
    expect(screen.getByRole("button", { name: "Save" }).hasAttribute("disabled")).toBe(false);
    expect(pendingsAdded(observer)).toEqual([]);
    observer.disconnect();
  });
});

describe("/store/$id/edit", () => {
  it("opens the app on its compose file, and another file from the tree", async () => {
    editor();
    renderAt("/store/alpha/edit");

    expect(await screen.findByRole("heading", { name: "Alpha" })).toBeDefined();
    await waitFor(() => expect(editorText()).toContain("alpha: {}"));

    fireEvent.click(screen.getByRole("button", { name: "settings.yml" }));

    await waitFor(() => expect(editorText()).toContain("level: debug"));
    expect(screen.getByText("config/settings.yml", { selector: "p" })).toBeDefined();
  });

  it("keeps a change that lands during another file's read in the file shown, and none in the file read", async () => {
    editor();

    const reads = heldReads();

    renderAt("/store/alpha/edit");
    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    fireEvent.click(fileRow("settings.yml"));
    await waitFor(() => expect(shownView().closest("[inert]")).not.toBeNull());

    // As an input method that ends its composition after the tap: inert keeps the keys out, not a late change.
    typeInEditor("# late\n");
    await reads.answer("config/settings.yml");
    await waitFor(() => expect(editorText()).toContain("level: debug"));

    expect(editorText()).not.toContain("# late");
    expect(isUnsaved("settings.yml")).toBe(false);
    expect(isUnsaved("compose.yml")).toBe(true);

    fireEvent.click(fileRow("compose.yml"));
    await waitFor(() => expect(editorText()).toContain("# late"));
  });

  it("shows the last file selected once read, not one selected before it whose read ends first", async () => {
    editor({
      list: { ...alpha, files: [...alpha.files, "notes.yml"] },
      sources: { ...files, "notes.yml": "notes: 1\n" },
    });

    const reads = heldReads({ ...files, "notes.yml": "notes: 1\n" });

    renderAt("/store/alpha/edit");
    await waitFor(() => expect(editorText()).toContain("alpha: {}"));

    const view = shownView();

    fireEvent.click(fileRow("settings.yml"));
    fireEvent.click(fileRow("notes.yml"));
    await reads.answer("config/settings.yml");
    await act(nextTask);

    expect(editorText()).toContain("alpha: {}");
    expect(screen.getByText("compose.yml", { selector: "p" })).toBeDefined();
    expect(view.closest("[inert]")).not.toBeNull();

    await reads.answer("notes.yml");
    await waitFor(() => expect(editorText()).toContain("notes: 1"));
    expect(screen.getByText("notes.yml", { selector: "p" })).toBeDefined();

    fireEvent.click(fileRow("settings.yml"));
    await waitFor(() => expect(editorText()).toContain("level: debug"));
    expect(shownView()).toBe(view);
  });

  it("keeps the edits of both files when one is left and come back to before its read ends", async () => {
    editor();

    const reads = heldReads();

    renderAt("/store/alpha/edit");
    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    typeInEditor("# compose\n");
    fireEvent.click(fileRow("settings.yml"));
    fireEvent.click(fileRow("compose.yml"));

    // Back at once: no wait, the edit there.
    expect(shownView().closest("[inert]")).toBeNull();
    expect(editorText()).toContain("# compose");

    await reads.answer("config/settings.yml");
    fireEvent.click(fileRow("settings.yml"));
    await waitFor(() => expect(editorText()).toContain("level: debug"));
    typeInEditor("# settings\n");
    fireEvent.click(fileRow("compose.yml"));

    expect(editorText()).toContain("# compose");
    expect(editorText()).not.toContain("# settings");

    fireEvent.click(fileRow("settings.yml"));

    expect(editorText()).toContain("# settings");
    expect(editorText()).not.toContain("# compose");
  });

  it("opens a file whatever its name, `constructor` included", async () => {
    editor({
      list: { ...alpha, files: ["compose.yml", "constructor"] },
      sources: { ...files, constructor: "built\n" },
    });

    renderAt("/store/alpha/edit");
    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    fireEvent.click(screen.getByRole("button", { name: "constructor" }));

    await waitFor(() => expect(editorText()).toContain("built"));
    expect(screen.queryByLabelText("unsaved changes")).toBeNull();
  });

  it("brings a file back with its cursor, in the same view", async () => {
    editor({
      sources: {
        ...files,
        "compose.yml": "name: alpha\nservices:\n  db:\n    image: postgres\n  web:\n    image: nginx\n",
      },
    });

    renderAt("/store/alpha/edit");
    fireEvent.click(await (await servicesPanel()).findByRole("button", { name: /web/ }));
    await waitFor(() => expect(cursorLine()).toMatch(/^web:/));

    const view = shownView();

    fireEvent.click(screen.getByRole("button", { name: "settings.yml" }));
    await waitFor(() => expect(editorText()).toContain("level: debug"));
    fireEvent.click(screen.getByRole("button", { name: "compose.yml" }));
    await waitFor(() => expect(editorText()).toContain("name: alpha"));

    expect(cursorLine()).toMatch(/^web:/);
    expect(shownView()).toBe(view);
  });

  it("covers the view with an empty box when a file cannot be read, and shows it again, the same, on another", async () => {
    editor({ list: { ...alpha, files: [...alpha.files, "gone.yml"] } });
    renderAt("/store/alpha/edit");
    await waitFor(() => expect(editorText()).toContain("alpha: {}"));

    const view = shownView();
    const scroller = view.querySelector(".cm-scroller");

    if (scroller) {
      scroller.scrollTop = 400;
    }

    fireEvent.click(screen.getByRole("button", { name: "gone.yml" }));

    expect((await screen.findByRole("alert")).textContent).toContain("gone.yml");
    expect(screen.getByText("gone.yml", { selector: "p" })).toBeDefined();
    expect(shownView()).toBe(view);
    // Unseen, not out of the layout: a browser resets the scroll of an element under `display: none`, which the view
    // would then keep as the file's. jsdom applies no CSS: this checks the classes.
    expect(view.closest(".invisible")).not.toBeNull();
    expect(view.closest(".hidden")).toBeNull();
    // Not dimmed behind the box: the file shown next would come back dimmed.
    expect(view.closest(".opacity-50")).toBeNull();
    expect(screen.getByRole("button", { name: "Save" }).hasAttribute("disabled")).toBe(true);

    fireEvent.click(screen.getByRole("button", { name: "compose.yml" }));

    await waitFor(() => expect(view.closest(".invisible")).toBeNull());
    expect(editorText()).toContain("alpha: {}");
    expect(shownView()).toBe(view);
    expect(scroller?.scrollTop).toBe(400);
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("saves the open file, and shows why compose refused it under the editor", async () => {
    const saved: { path: string; body: FileSource }[] = [];

    editor();
    network.use(
      getEditorWriteMockHandler(async ({ request }) => {
        saved.push({ path: pathOf(request), body: await request.json() });

        throw problem(400, "docker rejects compose.yml:\nservices.alpha.image must be a string");
      }),
    );

    renderAt("/store/alpha/edit");
    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    const refusals = await screen.findAllByText(/services\.alpha\.image must be a string/);

    // Under the editor alone: a form's refusal is no toast.
    expect(refusals.map(refusal => refusal.tagName)).toEqual(["PRE"]);
    expect(saved).toEqual([{ path: "compose.yml", body: { source: "services:\n  alpha: {}\n" } }]);
  });

  it("shows a refusal of the server under the file saved, as an alert, and none under another", async () => {
    editor();
    network.use(
      getEditorWriteMockHandler(({ request }) => {
        throw coded(400, {
          code: "editor.invalid_file",
          params: { path: pathOf(request), reason: "mapping values are not allowed here" },
          message: "invalid file",
        });
      }),
    );

    renderAt("/store/alpha/edit");
    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    fireEvent.click(screen.getByRole("button", { name: "settings.yml" }));
    await waitFor(() => expect(editorText()).toContain("level: debug"));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    const refusal = await screen.findByRole("alert");

    expect(refusal.tagName).toBe("PRE");
    expect(refusal.textContent).toBe("config/settings.yml is not valid: mapping values are not allowed here.");

    // Not the compose file's: it shows none.
    fireEvent.click(screen.getByRole("button", { name: "compose.yml" }));
    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    expect(screen.queryByText(/is not valid/)).toBeNull();
  });

  it("keeps the refusal of the file on screen under it while the next file is read", async () => {
    editor();

    const reads = heldReads();

    network.use(
      getEditorWriteMockHandler(({ request }) => {
        throw coded(400, {
          code: "editor.invalid_file",
          params: { path: pathOf(request), reason: "mapping values are not allowed here" },
          message: "invalid file",
        });
      }),
    );

    renderAt("/store/alpha/edit");
    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await screen.findByRole("alert");
    fireEvent.click(fileRow("settings.yml"));
    await waitFor(() => expect(shownView().closest("[inert]")).not.toBeNull());

    expect(screen.getByRole("alert").textContent).toBe(
      "compose.yml is not valid: mapping values are not allowed here.",
    );

    await reads.answer("config/settings.yml");
    await waitFor(() => expect(editorText()).toContain("level: debug"));

    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("shows why a new file was refused under its path, which stays to be changed", async () => {
    editor();
    network.use(
      getEditorCreateMockHandler(({ request }) => {
        throw coded(400, { code: "editor.hidden_file", params: { path: pathOf(request) }, message: "hidden file" });
      }),
    );

    renderAt("/store/alpha/edit");
    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    fireEvent.click(screen.getByRole("button", { name: "New file" }));

    const path = screen.getByLabelText<HTMLInputElement>("Path of the new file");

    fireEvent.change(path, { target: { value: ".secret" } });
    fireEvent.submit(path.closest("form")!);

    const refusal = await screen.findByText(".secret leads to a hidden file.");

    expect(path.value).toBe(".secret");
    expect(path.getAttribute("aria-invalid")).toBe("true");
    expect(path.getAttribute("aria-describedby")).toBe(refusal.id);
    expect(screen.getAllByText(".secret leads to a hidden file.")).toHaveLength(1);

    fireEvent.change(path, { target: { value: "notes.md" } });

    expect(screen.queryByText(".secret leads to a hidden file.")).toBeNull();
  });

  it("sends one create for a path submitted twice while it runs", async () => {
    let answer: () => void = () => {};
    const created: string[] = [];

    editor();
    network.use(
      getEditorCreateMockHandler(async ({ request }) => {
        created.push(pathOf(request));
        await new Promise<void>(resolve => (answer = resolve));

        return { path: pathOf(request), source: "" };
      }),
    );

    renderAt("/store/alpha/edit");
    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    fireEvent.click(screen.getByRole("button", { name: "New file" }));

    const path = screen.getByLabelText("Path of the new file");

    fireEvent.change(path, { target: { value: "notes.md" } });
    fireEvent.submit(path.closest("form")!);
    await waitFor(() => expect(created).toEqual(["notes.md"]));
    fireEvent.submit(path.closest("form")!);
    answer();

    expect(await screen.findByText("notes.md", { selector: "p" })).toBeDefined();
    expect(created).toEqual(["notes.md"]);
  });

  it("creates a file, then opens it", async () => {
    const created: string[] = [];

    editor();
    network.use(
      getEditorCreateMockHandler(({ request }) => {
        created.push(pathOf(request));

        return { path: pathOf(request), source: "" };
      }),
    );

    renderAt("/store/alpha/edit");
    await waitFor(() => expect(editorText()).toContain("alpha: {}"));

    const view = shownView();

    fireEvent.click(screen.getByRole("button", { name: "New file" }));

    const path = screen.getByLabelText("Path of the new file");

    fireEvent.change(path, { target: { value: "notes.md" } });
    fireEvent.submit(path.closest("form")!);

    expect(await screen.findByText("notes.md", { selector: "p" })).toBeDefined();
    expect(created).toEqual(["notes.md"]);
    // Empty, in the same view.
    expect(editorText()).toBe("");
    expect(shownView()).toBe(view);
    // Its row in the tree, and the toggle that names the open file below `md`.
    expect(screen.getAllByRole("button", { name: "notes.md" })).toHaveLength(2);
  });

  it("says why an app cannot be edited rather than open its compose file", async () => {
    editor();
    network.use(
      getEditorReadMockHandler(() => {
        throw problem(400, "compose.yml leads outside the app alpha");
      }),
    );

    renderAt("/store/alpha/edit");

    expect(await screen.findByText("This app cannot be edited here")).toBeDefined();
    expect(screen.getByText("Compose.yml leads outside the app alpha.")).toBeDefined();
    expect(screen.queryByRole("button", { name: "Save" })).toBeNull();
  });

  it("keeps no copy of the app's files once it is left, as they may hold secrets", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    editor();

    const router = renderAt("/store/alpha/edit");
    const { queryClient } = router.options.context;

    const kept = () =>
      [
        getEditorFilesQueryKey("alpha"),
        getEditorReadQueryKey("alpha", { path: "compose.yml" }),
        getEditorReadQueryKey("alpha", { path: "config/settings.yml" }),
      ].filter(queryKey => queryClient.getQueryData(queryKey) !== undefined);

    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    fireEvent.click(screen.getByRole("button", { name: "settings.yml" }));
    await waitFor(() => expect(editorText()).toContain("level: debug"));
    await act(() => router.navigate({ to: "/$", params: { _splat: "nowhere" } }));

    await act(() => vi.advanceTimersByTimeAsync(0));

    expect(kept()).toEqual([]);
  });

  it("shows why its compose file cannot be read again when opened again, not the copy of the last visit", async () => {
    await reopenOnFailedRead({ isBackAtOnce: false });

    await expectCannotBeEdited();
  });

  it("shows why its compose file cannot be read again when opened again at once, its last read still cached", async () => {
    await reopenOnFailedRead({ isBackAtOnce: true });

    await expectCannotBeEdited();
  });

  it("keeps the editor and its draft when its compose file's read again behind it fails", async () => {
    let isDown = false;

    // The compose file's read alone fails: the list of the files is read again as before.
    editor();
    network.use(
      getEditorReadMockHandler(({ request }): AppFile => {
        if (isDown) {
          throw problem(400, "compose.yml leads outside the app alpha");
        }

        return { path: pathOf(request), source: files["compose.yml"]! };
      }),
    );

    const { queryClient } = renderAt("/store/alpha/edit").options.context;

    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    typeInEditor("# draft\n");
    isDown = true;
    // As a save of compose.yml, a sync or an install does: the store's apps read again, the app's files under them.
    await act(() => queryClient.invalidateQueries({ queryKey: getStoreAppsQueryKey() }));
    await waitFor(() =>
      expect(queryClient.getQueryState(getEditorReadQueryKey("alpha", { path: "compose.yml" }))?.status).toBe("error"),
    );

    // What the failure renders, once Query has told its observers.
    await act(nextTask);

    expect(editorText()).toContain("# draft");
    expect(screen.getAllByLabelText("unsaved changes").length).toBeGreaterThan(0);
  });

  it("says the store has no such app", async () => {
    const noDelta = () => {
      throw problem(404, "the store has no app delta");
    };

    editor({
      docker: () => {
        throw coded(404, {
          code: "docker.unknown_project",
          params: { project: "delta" },
          message: "no app delta is installed",
        });
      },
    });

    network.use(getEditorFilesMockHandler(noDelta), getEditorReadMockHandler(noDelta));

    renderAt("/store/delta/edit");

    expect(await screen.findByText("The store has no app delta.")).toBeDefined();
    expect(screen.queryByText("This app cannot be edited here")).toBeNull();
  });

  it("lists the services Docker runs, each unfolding into its containers and their logs", async () => {
    editor();
    renderAt("/store/alpha/edit");

    const panel = await servicesPanel();
    const web = await panel.findByRole("button", { name: /web/ });

    expect(web.getAttribute("title")).toBe("Partial");
    expect(within(web).getByText("1/2")).toBeDefined();
    expect(panel.queryByText("alpha-web-1")).toBeNull();

    fireEvent.click(web);

    expect(web.getAttribute("aria-expanded")).toBe("true");
    expect(panel.getByText("alpha-web-1")).toBeDefined();
    expect(panel.getByText("Running")).toBeDefined();
    expect(panel.getByText("Exited")).toBeDefined();
    expect(panel.getByRole("button", { name: "View the logs of alpha-web-2" })).toBeDefined();
  });

  it("says an app installed but never started has no containers", async () => {
    editor({ docker: () => neverStarted });
    renderAt("/store/alpha/edit");

    const panel = await servicesPanel();

    expect(await panel.findByText("No containers: the app is not started.")).toBeDefined();
  });

  it("says the app is not installed, by the code of Docker's 404, and marks each service as not created", async () => {
    editor({
      docker: () => {
        throw notInstalled();
      },
    });

    renderAt("/store/alpha/edit");

    const panel = await servicesPanel();

    expect(await panel.findByText("The app is not installed.")).toBeDefined();
    expect(panel.queryByRole("button", { name: "Retry" })).toBeNull();
    await waitFor(() => expect(lineOf("alpha:")).toContain("not created"));
  });

  it("tells a 404 of no such code by why it failed, with a Retry, not as an app not installed", async () => {
    editor({
      docker: () => {
        throw problem(404, "no route");
      },
    });

    renderAt("/store/alpha/edit");

    const panel = await servicesPanel();

    expect(await panel.findByText("Could not read the services")).toBeDefined();
    expect(panel.getByText("No route.")).toBeDefined();
    expect(panel.getByRole("button", { name: "Retry" })).toBeDefined();
    expect(panel.queryByText("The app is not installed.")).toBeNull();
  });

  it("ends each service's line of compose.yml with its mark, live, and says one has no container", async () => {
    const { stats } = editor({
      sources: { ...files, "compose.yml": "services:\n  web:\n    image: nginx\n  db:\n    image: postgres\n" },
    });

    renderAt("/store/alpha/edit");

    await waitFor(() => expect(lineOf("web:")).toBe("web:1/2 · — · —"));
    expect(lineOf("db:")).toBe("db:not created");
    expect(lineOf("image: nginx")).toBe("image: nginx");

    await waitFor(() => expect(stats.urls).toHaveLength(1));
    act(() =>
      stats.send({
        containers: {
          ["a".repeat(64)]: {
            cpuPercent: 12,
            memoryUsage: 1.5 * 1024 * 1024,
            memoryLimit: null,
            memoryPercent: null,
            networkRx: null,
            networkTx: null,
            blockRead: null,
            blockWrite: null,
          },
        },
      }),
    );

    await waitFor(() => expect(lineOf("web:")).toBe("web:1/2 · 12.0% · 1.5 MiB"));
  });

  it("marks nothing while Docker does not answer, rather than every service as not created", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    editor({
      docker: () => {
        throw coded(503, { code: "docker.unavailable", message: "the Docker daemon could not be read" });
      },
    });

    // The server serves none of the Docker values either.
    network.use(followFeed(() => ({ failing: true, version: null })).handler);

    renderAt("/store/alpha/edit");

    const panel = await servicesPanel();

    await vi.advanceTimersByTimeAsync(8_000);
    await panel.findByText("Could not read the services");

    expect(lineOf("alpha:")).toBe("alpha: {}");
  });

  it("says why Docker could not be read, then reads it again on Retry", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let isDown = true;

    editor({
      docker: () => {
        if (isDown) {
          throw coded(503, { code: "docker.unavailable", message: "the Docker daemon could not be read" });
        }

        return running;
      },
    });

    // The server serves none of the Docker values either, until it does: the Retry reads it.
    network.use(followFeed(() => ({ failing: true, version: null })).handler);

    renderAt("/store/alpha/edit");

    const panel = await servicesPanel();

    // The query's three retries, a second, two and four apart.
    await vi.advanceTimersByTimeAsync(8_000);

    expect(await panel.findByText("Could not read the services")).toBeDefined();
    expect(panel.getByText(/The Docker daemon could not be read/)).toBeDefined();

    isDown = false;
    fireEvent.click(panel.getByRole("button", { name: "Retry" }));

    expect(await panel.findByText("web")).toBeDefined();
    expect(panel.queryByText("Could not read the services")).toBeNull();
  });

  it("shows only why a read again failed, not the services it read before", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let isDown = false;
    const follow = followFeed();

    editor({
      docker: () => {
        if (isDown) {
          throw coded(503, { code: "docker.unavailable", message: "the Docker daemon could not be read" });
        }

        return running;
      },
    });

    network.use(follow.handler);
    renderAt("/store/alpha/edit");

    const panel = await servicesPanel();

    await panel.findByText("web");

    isDown = true;
    // A change of the containers, then the read's retries.
    await tell(follow, { kind: "containers", failing: false, version: "v2" });
    await act(() => vi.advanceTimersByTimeAsync(8_000));

    expect(await panel.findByText("Could not read the services")).toBeDefined();
    expect(panel.queryByText("web")).toBeNull();
  });

  it("reads the services again as the follow stream says the containers changed", async () => {
    let detail = neverStarted;
    const calls = countCalls();
    const follow = followFeed();

    editor({ docker: () => detail });
    network.use(follow.handler);
    renderAt("/store/alpha/edit");

    const panel = await servicesPanel();

    await panel.findByText("No containers: the app is not started.");

    const before = calls("GET /api/docker/apps/alpha");

    detail = running;
    await tell(follow, { kind: "containers", failing: false, version: "v2" });

    expect(await panel.findByText("web")).toBeDefined();
    expect(calls("GET /api/docker/apps/alpha")).toBe(before + 1);
  });

  it("reads the services again at once when a save changed a compose file", async () => {
    let detail = neverStarted;
    const calls = countCalls();

    editor({ docker: () => detail });
    network.use(getEditorWriteMockHandler({ composeChanged: true }));
    renderAt("/store/alpha/edit");

    const panel = await servicesPanel();

    await panel.findByText("No containers: the app is not started.");
    await waitFor(() => expect(editorText()).toContain("alpha: {}"));

    const before = calls("GET /api/docker/apps/alpha");

    detail = running;
    typeInEditor("# draft\n");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    expect(await panel.findByText("web")).toBeDefined();
    expect(calls("GET /api/docker/apps/alpha")).toBe(before + 1);
  });

  it("unfolds a service in the panel from its mark, and scrolls to its row each time, unfolded already or not", async () => {
    const scrollIntoView = vi.spyOn(Element.prototype, "scrollIntoView");

    editor({
      sources: { ...files, "compose.yml": "services:\n  web:\n    image: nginx\n  db:\n    image: postgres\n" },
    });

    renderAt("/store/alpha/edit");

    const panel = await servicesPanel();
    const web = await panel.findByRole("button", { name: /web/ });
    const mark = await screen.findByTitle("Show the web service");

    expect(web.getAttribute("aria-expanded")).toBe("false");
    // A service with no container has nothing to unfold: its mark is no button.
    expect(screen.queryByTitle("Show the db service")).toBeNull();

    /** How many times the page scrolled to web's row. */
    const webScrolls = () =>
      scrollIntoView.mock.contexts.filter(row => row instanceof Element && row.contains(web)).length;

    fireEvent.click(mark);

    expect(web.getAttribute("aria-expanded")).toBe("true");
    expect(panel.getByText("alpha-web-1")).toBeDefined();
    expect(webScrolls()).toBe(1);

    // Scrolled away meanwhile, the row is shown again by a second click on its mark.
    fireEvent.click(screen.getByTitle("Show the web service"));

    expect(web.getAttribute("aria-expanded")).toBe("true");
    expect(webScrolls()).toBe(2);
  });

  it("starts another app's editor over, with no service unfolded or shown from the last one", async () => {
    editor({
      sources: {
        ...files,
        "compose.yml": "name: alpha\nservices:\n  db:\n    image: postgres\n  web:\n    image: nginx\n",
      },
    });

    const router = renderAt("/store/alpha/edit");

    fireEvent.click(await (await servicesPanel()).findByRole("button", { name: /web/ }));
    await waitFor(() => expect(cursorLine()).toMatch(/^web:/));

    await act(() => router.navigate({ to: "/store/$id/edit", params: { id: "beta" } }));

    const web = await (await servicesPanel()).findByRole("button", { name: /web/ });

    await waitFor(() => expect(editorText()).toContain("name: alpha"));
    expect(web.getAttribute("aria-expanded")).toBe("false");
    expect(cursorLine()).toBe("name: alpha");
  });

  it("opens compose.yml at a service from its row, from another file, and folds it back", async () => {
    editor({
      sources: {
        ...files,
        "compose.yml": "name: alpha\nservices:\n  db:\n    image: postgres\n  web:\n    image: nginx\n",
      },
    });

    renderAt("/store/alpha/edit");

    const panel = await servicesPanel();
    const web = await panel.findByRole("button", { name: /web/ });

    await waitFor(() => expect(editorText()).toContain("name: alpha"));

    const view = shownView();

    fireEvent.click(screen.getByRole("button", { name: "settings.yml" }));
    await waitFor(() => expect(editorText()).toContain("level: debug"));

    fireEvent.click(web);

    await waitFor(() => expect(cursorLine()).toMatch(/^web:/));
    expect(screen.getByText("compose.yml", { selector: "p" })).toBeDefined();
    expect(shownView()).toBe(view);
    expect(web.getAttribute("aria-expanded")).toBe("true");

    fireEvent.click(web);

    expect(web.getAttribute("aria-expanded")).toBe("false");
    expect(panel.queryByText("alpha-web-1")).toBeNull();
  });

  it("opens compose.yml at a service asked before the files came, then lets another file open", async () => {
    let answer: (list: AppFileList) => void = () => {};

    editor({
      sources: {
        ...files,
        "compose.yml": "name: alpha\nservices:\n  db:\n    image: postgres\n  web:\n    image: nginx\n",
      },
    });

    network.use(getEditorFilesMockHandler(failingOnce(() => new Promise<AppFileList>(resolve => (answer = resolve)))));
    renderAt("/store/alpha/edit");

    fireEvent.click(await (await servicesPanel()).findByRole("button", { name: /web/ }));
    act(() => answer(alpha));
    await waitFor(() => expect(cursorLine()).toMatch(/^web:/));

    fireEvent.click(screen.getByRole("button", { name: "settings.yml" }));
    await waitFor(() => expect(editorText()).toContain("level: debug"));
    await act(nextTask);

    expect(screen.getByText("config/settings.yml", { selector: "p" })).toBeDefined();
  });

  it("reads a file selected again while its read runs once, and fails it once", async () => {
    const reads: string[] = [];
    let fail: () => void = () => {};

    editor({ list: { ...alpha, files: [...alpha.files, "gone.yml"] } });
    network.use(
      getEditorReadMockHandler(async ({ request }): Promise<AppFile> => {
        const path = pathOf(request);

        reads.push(path);

        if (path === "gone.yml") {
          await new Promise<void>(resolve => (fail = resolve));

          throw problem(404, "the app alpha has no file gone.yml");
        }

        return { path, source: files["compose.yml"] ?? "" };
      }),
    );

    renderAt("/store/alpha/edit");
    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    fireEvent.click(fileRow("gone.yml"));
    await waitFor(() => expect(reads).toContain("gone.yml"));
    fireEvent.click(fileRow("compose.yml"));
    fireEvent.click(fileRow("gone.yml"));
    await act(nextTask);

    // One read for both: Query gives the second the read in flight.
    expect(reads.filter(path => path === "gone.yml")).toEqual(["gone.yml"]);

    act(() => fail());

    expect((await screen.findByRole("alert")).textContent).toContain("gone.yml");
  });

  it("opens compose.yml at a service from another file after a read again of compose.yml failed, then lets another open", async () => {
    let isDown = false;

    editor({
      sources: {
        ...files,
        "compose.yml": "name: alpha\nservices:\n  db:\n    image: postgres\n  web:\n    image: nginx\n",
      },
    });

    network.use(
      getEditorReadMockHandler(({ request }): AppFile => {
        const path = pathOf(request);

        if (isDown && path === "compose.yml") {
          throw problem(400, "compose.yml leads outside the app alpha");
        }

        return {
          path,
          source: path === "compose.yml" ? "name: alpha\nservices:\n  web:\n    image: nginx\n" : (files[path] ?? ""),
        };
      }),
    );

    const { queryClient } = renderAt("/store/alpha/edit").options.context;
    const web = await (await servicesPanel()).findByRole("button", { name: /web/ });

    await waitFor(() => expect(editorText()).toContain("name: alpha"));
    isDown = true;
    await act(() => queryClient.invalidateQueries({ queryKey: getStoreAppsQueryKey() }));
    await waitFor(() =>
      expect(queryClient.getQueryState(getEditorReadQueryKey("alpha", { path: "compose.yml" }))?.status).toBe("error"),
    );

    fireEvent.click(fileRow("settings.yml"));
    await waitFor(() => expect(editorText()).toContain("level: debug"));
    fireEvent.click(web);
    await waitFor(() => expect(cursorLine()).toMatch(/^web:/));

    fireEvent.click(fileRow("settings.yml"));
    await waitFor(() => expect(editorText()).toContain("level: debug"));
    await act(nextTask);

    expect(screen.getByText("config/settings.yml", { selector: "p" })).toBeDefined();
  });
});

/** Signs out from the user menu, opened unless it is open still, as it stays after Stay. */
async function signOutFromMenu() {
  if (!screen.queryByRole("menuitem", { name: "Sign out" })) {
    fireEvent.click(screen.getByRole("button", { name: "User menu of Ana Lima" }));
  }

  fireEvent.click(await screen.findByRole("menuitem", { name: "Sign out" }));
}

describe("/store/$id/edit, left with unsaved files", () => {
  it("asks before another app's editor, naming the file, and keeps its draft on Stay", async () => {
    editor();

    const router = renderAt("/store/alpha/edit");

    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    typeInEditor("# draft\n");

    // Another file and back: a move inside the editor asks nothing.
    fireEvent.click(screen.getByRole("button", { name: "settings.yml" }));
    await waitFor(() => expect(editorText()).toContain("level: debug"));
    fireEvent.click(screen.getByRole("button", { name: /^compose\.yml/ }));
    await waitFor(() => expect(editorText()).toContain("# draft"));
    expect(screen.queryByRole("alertdialog")).toBeNull();

    act(() => void router.navigate({ to: "/store/$id/edit", params: { id: "beta" } }));

    const dialog = await leaveDialog();

    expect(within(dialog).getByText("Leave with 1 unsaved file?")).toBeDefined();
    expect(within(dialog).getByText("Your changes to compose.yml are not saved. Leaving drops them.")).toBeDefined();

    fireEvent.click(within(dialog).getByRole("button", { name: "Stay" }));

    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    expect(router.state.location.pathname).toBe("/store/alpha/edit");
    expect(editorText()).toContain("# draft");
  });

  it("stays on Escape, as on Stay", async () => {
    editor();

    const router = renderAt("/store/alpha/edit");

    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    typeInEditor("# draft\n");
    act(() => void router.navigate({ href: "/nowhere" }));
    fireEvent.keyDown(await leaveDialog(), { key: "Escape" });

    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    expect(router.state.location.pathname).toBe("/store/alpha/edit");
    expect(editorText()).toContain("# draft");
  });

  it("answers a navigation held as Stay when another comes, and asks about the new one", async () => {
    editor();

    const router = renderAt("/store/alpha/edit");

    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    typeInEditor("# draft\n");

    // A sign-out asks first, and is held; a navigation comes meanwhile, as Back or a 401's.
    const signOutAsked = mayLeave(router.history, "/login");

    await leaveDialog();
    act(() => void router.navigate({ href: "/nowhere" }));

    expect(await signOutAsked).toBe(false);

    fireEvent.click(within(await leaveDialog()).getByRole("button", { name: "Discard and leave" }));

    await waitFor(() => expect(router.state.location.pathname).toBe("/nowhere"));
  });

  it("answers a navigation held as Stay when the editor goes while it asks", async () => {
    editor();

    const router = renderAt("/store/alpha/edit");

    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    typeInEditor("# draft\n");

    const signOutAsked = mayLeave(router.history, "/login");

    await leaveDialog();
    // The editor replaced, as by an error or a page not found: here, the whole page gone.
    cleanup();

    expect(await signOutAsked).toBe(false);
  });

  it("lets the navigation go when a save that ends while the dialog is open leaves nothing unsaved", async () => {
    let answerSave: () => void = () => {};
    const saveAnswered = new Promise<void>(resolve => (answerSave = resolve));

    editor();
    network.use(
      getEditorWriteMockHandler(async () => {
        await saveAnswered;

        return { composeChanged: false };
      }),
    );

    const router = renderAt("/store/alpha/edit");

    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    typeInEditor("# draft\n");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    act(() => void router.navigate({ href: "/nowhere" }));

    expect(within(await leaveDialog()).getByText("Leave with 1 unsaved file?")).toBeDefined();

    act(() => answerSave());

    await waitFor(() => expect(router.state.location.pathname).toBe("/nowhere"));
    expect(screen.queryByRole("alertdialog")).toBeNull();
  });

  it("names the files unsaved when it asked, until it is answered, as while it closes", async () => {
    let answerSave: () => void = () => {};
    const saveAnswered = new Promise<void>(resolve => (answerSave = resolve));

    editor();
    network.use(
      getEditorWriteMockHandler(async () => {
        await saveAnswered;

        return { composeChanged: false };
      }),
    );

    const router = renderAt("/store/alpha/edit");

    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    typeInEditor("# draft\n");
    fireEvent.click(screen.getByRole("button", { name: "settings.yml" }));
    await waitFor(() => expect(editorText()).toContain("level: debug"));
    typeInEditor("# draft\n");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    act(() => void router.navigate({ href: "/nowhere" }));

    const dialog = await leaveDialog();

    act(() => answerSave());

    // Saved meanwhile, settings.yml is no longer unsaved; the dialog still names what it asked about.
    await waitFor(() => expect(screen.getAllByLabelText("unsaved changes")).toHaveLength(1));
    expect(within(dialog).getByText("Leave with 2 unsaved files?")).toBeDefined();
    expect(
      within(dialog).getByText(
        "Your changes to compose.yml and config/settings.yml are not saved. Leaving drops them.",
      ),
    ).toBeDefined();
  });

  it("registers its blocker once while the files are unsaved, not at each keystroke", async () => {
    editor();

    const router = renderAt("/store/alpha/edit");
    const block = vi.spyOn(router.history, "block");

    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    typeInEditor("a");
    typeInEditor("b");
    typeInEditor("c");

    await waitFor(() => expect(editorText()).toContain("cba"));
    expect(block).toHaveBeenCalledTimes(1);
  });

  it("leaves on Discard and leave, naming every unsaved file", async () => {
    editor();

    const router = renderAt("/store/alpha/edit");

    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    typeInEditor("# draft\n");
    fireEvent.click(screen.getByRole("button", { name: "settings.yml" }));
    await waitFor(() => expect(editorText()).toContain("level: debug"));
    typeInEditor("# draft\n");

    act(() => void router.navigate({ to: "/store/$id/edit", params: { id: "beta" } }));

    const dialog = await leaveDialog();

    expect(within(dialog).getByText("Leave with 2 unsaved files?")).toBeDefined();
    expect(
      within(dialog).getByText(
        "Your changes to compose.yml and config/settings.yml are not saved. Leaving drops them.",
      ),
    ).toBeDefined();

    fireEvent.click(within(dialog).getByRole("button", { name: "Discard and leave" }));

    await waitFor(() => expect(router.state.location.pathname).toBe("/store/beta/edit"));
    // Beta's editor starts over, on its compose file as read, with nothing unsaved.
    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    expect(editorText()).not.toContain("# draft");
    expect(screen.queryByLabelText("unsaved changes")).toBeNull();
  });

  it("asks nothing to leave with every file saved, or once its draft is saved", async () => {
    editor();
    network.use(getEditorWriteMockHandler({ composeChanged: false }));

    const router = renderAt("/store/alpha/edit");

    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    await act(() => router.navigate({ to: "/store/$id/edit", params: { id: "beta" } }));
    expect(router.state.location.pathname).toBe("/store/beta/edit");

    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    typeInEditor("# draft\n");
    act(() => void router.navigate({ href: "/nowhere" }));
    fireEvent.click(within(await leaveDialog()).getByRole("button", { name: "Stay" }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());

    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText("compose.yml was saved.")).toBeDefined();

    await act(() => router.navigate({ href: "/nowhere" }));

    expect(router.state.location.pathname).toBe("/nowhere");
    expect(screen.queryByRole("alertdialog")).toBeNull();
  });

  it("asks before a reload or a closed tab only while a file is unsaved", async () => {
    editor();
    network.use(getEditorWriteMockHandler({ composeChanged: false }));
    renderInBrowserAt("/store/alpha/edit");

    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    expect(asksBeforeUnload()).toBe(false);

    typeInEditor("# draft\n");

    await waitFor(() => expect(asksBeforeUnload()).toBe(true));

    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText("compose.yml was saved.")).toBeDefined();

    await waitFor(() => expect(asksBeforeUnload()).toBe(false));
  });

  it("asks before a session found expired leaves for the sign-in, and keeps the draft on Stay", async () => {
    editor();
    network.use(
      getEditorWriteMockHandler(() => {
        throw problem(401, "sign in again");
      }),
    );

    const router = renderAt("/store/alpha/edit");

    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    typeInEditor("# draft\n");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    fireEvent.click(within(await leaveDialog()).getByRole("button", { name: "Stay" }));

    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    expect(router.state.location.pathname).toBe("/store/alpha/edit");
    expect(editorText()).toContain("# draft");

    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    fireEvent.click(within(await leaveDialog()).getByRole("button", { name: "Discard and leave" }));

    await waitFor(() => expect(router.state.location.pathname).toBe("/login"));
  });

  it("asks before signing out, sends nothing on Stay, and signs out from the editor, then leaves, on Discard and leave", async () => {
    const calls = countCalls();
    const signedOutAt: string[] = [];

    editor();
    network.use(
      getAuthLogoutMockHandler(() => {
        signedOutAt.push(router.state.location.pathname);
      }),
    );

    const router = renderAt("/store/alpha/edit");

    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    typeInEditor("# draft\n");
    await signOutFromMenu();

    fireEvent.click(within(await leaveDialog()).getByRole("button", { name: "Stay" }));

    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    expect(router.state.location.pathname).toBe("/store/alpha/edit");
    expect(editorText()).toContain("# draft");
    expect(calls("POST /api/auth/logout")).toBe(0);

    await signOutFromMenu();
    fireEvent.click(within(await leaveDialog()).getByRole("button", { name: "Discard and leave" }));

    // Signed out from the editor, then gone to the sign-in without being asked again.
    await waitFor(() => expect(router.state.location.pathname).toBe("/login"));
    expect(signedOutAt).toEqual(["/store/alpha/edit"]);
    expect(screen.queryByRole("alertdialog")).toBeNull();
  });

  it("goes to the sign-in, asking nothing again and saying nothing, when the sign-out finds the session expired", async () => {
    editor();
    network.use(
      getAuthLogoutMockHandler(() => {
        throw problem(401, "no session");
      }),
    );

    const router = renderAt("/store/alpha/edit");
    // A 401 taken for a session lost goes to `/login` by the router, which the editor would ask about again.
    const lost = vi.spyOn(router.options.context.session, "signedOut");

    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    typeInEditor("# draft\n");
    await signOutFromMenu();
    fireEvent.click(within(await leaveDialog()).getByRole("button", { name: "Discard and leave" }));

    await waitFor(() => expect(router.state.location.pathname).toBe("/login"));
    expect(lost).not.toHaveBeenCalled();
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(screen.queryByText("Could not sign you out. Try again.")).toBeNull();
    expect(router.options.context.queryClient.getQueryData(getAuthSessionQueryKey())).toBeUndefined();
  });

  it("keeps the draft, and says why, when the sign-out fails", async () => {
    editor();
    network.use(
      getAuthLogoutMockHandler(() => {
        throw problem(503, "the server is shutting down");
      }),
    );

    const router = renderAt("/store/alpha/edit");

    await waitFor(() => expect(editorText()).toContain("alpha: {}"));
    typeInEditor("# draft\n");
    await signOutFromMenu();
    fireEvent.click(within(await leaveDialog()).getByRole("button", { name: "Discard and leave" }));

    expect(await screen.findByText("Could not sign you out. Try again.")).toBeDefined();
    expect(screen.getByText("The server is shutting down.")).toBeDefined();
    expect(router.state.location.pathname).toBe("/store/alpha/edit");
    expect(editorText()).toContain("# draft");
    expect(screen.getAllByLabelText("unsaved changes").length).toBeGreaterThan(0);
  });
});
