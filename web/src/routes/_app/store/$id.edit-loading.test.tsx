import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import type { AppFile, AppFileList, ProjectDetail, StatsFrame } from "#libs/api";
import { getDockerProjectMockHandler, getEditorFilesMockHandler, getEditorReadMockHandler } from "#libs/api/mock";
import { feed, network, problem, versioned } from "#mock/network.ts";
import { renderAt } from "#mock/page.tsx";

const alpha: AppFileList = {
  app: { id: "alpha", name: "Alpha", icon: null, installed: true, swarmReady: false, url: null },
  files: ["compose.yml", "config/settings.yml"],
};

/** Alpha as Docker runs it: its service `web`, stopped, which no frame of the stats ever renders again. */
const stopped: ProjectDetail = {
  summary: {
    name: "alpha",
    icon: null,
    category: null,
    status: "stopped",
    serviceCount: 1,
    runningCount: 0,
    unhealthyCount: 0,
    containerIds: [],
    updateAvailable: false,
  },
  services: [{ name: "web", status: "stopped", runningCount: 0, unhealthyCount: 0, containers: [] }],
};

afterEach(cleanup);

/** The place of the editor's box: its `Pending`, while it waits. */
const editorPlace = () =>
  Array.from(document.querySelectorAll("[data-slot=pending]")).find(place => place.classList.contains("h-[65vh]"));

describe("/store/$id/edit, its reads slow", () => {
  it("keeps one box and one tree while its files are read again after its loader's read failed, Save disabled, then shows the service a row asked for meanwhile", async () => {
    let answer: () => void = () => {};
    const reads = new Promise<void>(resolve => (answer = resolve));
    let files = 0;

    network.use(
      getDockerProjectMockHandler(() => versioned(stopped)),
      feed<StatsFrame>("/api/docker/stats").handler,
      // The loader's read fails, once: the editor's frame shows while the page's own read runs.
      getEditorFilesMockHandler(async () => {
        files += 1;

        if (files === 1) {
          throw problem(503, "the store is busy");
        }

        await reads;

        return alpha;
      }),
      getEditorReadMockHandler(async (): Promise<AppFile> => ({
        path: "compose.yml",
        source: "services:\n  db: {}\n  web: {}\n",
      })),
    );

    renderAt("/store/alpha/edit");

    const panel = within(await screen.findByRole("region", { name: "The app's services" }));
    const place = editorPlace();
    // The toggle that names the open file below `md`, opened while the files are read.
    const opened = screen.getByRole("button", { name: "compose.yml", expanded: false });
    const toggle = () => screen.getByRole("button", { name: "compose.yml", expanded: true });

    expect(place?.textContent).toBe("Reading compose.yml…");
    fireEvent.click(opened);

    // A row asks for its service in compose.yml before the editor is there.
    fireEvent.click(await panel.findByRole("button", { name: /web/ }));
    // The same place waits on, its loader's delay not started over.
    expect(editorPlace()).toBe(place);
    expect(screen.getByRole("button", { name: "Save" }).hasAttribute("disabled")).toBe(true);
    act(() => answer());
    await screen.findByRole("button", { name: "settings.yml" });

    // CodeMirror is in the route's code: the editor comes with the reads, in the place's stead.
    await waitFor(() => expect(document.querySelector(".cm-content")?.textContent).toContain("web: {}"));

    expect(editorPlace()).toBeUndefined();
    expect(toggle()).toBe(opened);
    expect(screen.getByRole("button", { name: "Save" }).hasAttribute("disabled")).toBe(false);

    // The line ends with the service's mark: its start is the service.
    await waitFor(() => expect(document.querySelector(".cm-activeLine")?.textContent).toMatch(/^ {2}web: \{\}/));
  });
});
