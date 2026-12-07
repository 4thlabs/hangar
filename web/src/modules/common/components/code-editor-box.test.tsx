import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { inRouter } from "#mock/in-router.tsx";
import { pendingsAdded } from "#mock/pendings-added.ts";
import { CodeEditorBox } from "#modules/common/components/code-editor-box.tsx";
import { YamlEditor } from "#modules/common/components/yaml-editor.tsx";

afterEach(cleanup);

// jsdom applies no CSS: these check the classes.
describe("CodeEditorBox", () => {
  it("renders the editor in the first commit that has its file, and never commits a box for it", () => {
    const observer = new MutationObserver(() => {});

    observer.observe(document.body, { childList: true, subtree: true });

    const { container } = render(
      <>
        <YamlEditor source="level: debug\n" className="h-[60vh]" onChange={() => {}} refusal={undefined} />
        <CodeEditorBox
          defaultValue="services: {}\n"
          label="Reading compose.yml…"
          onChange={() => {}}
          className="h-[65vh]"
        />
      </>,
    );

    // Right after the render, with nothing awaited: no Suspense, no lazy code.
    expect(Array.from(container.querySelectorAll(".cm-content"), content => content.textContent)).toEqual([
      expect.stringContaining("level: debug"),
      expect.stringContaining("services: {}"),
    ]);

    expect(pendingsAdded(observer)).toEqual([]);
    observer.disconnect();
  });

  it("keeps the editor's box, a Pending of the size given, its bar past the router's delay, while its file is read", () => {
    const { container } = render(
      inRouter(
        <CodeEditorBox defaultValue={undefined} label="Reading .env…" onChange={() => {}} className="h-[50vh]" />,
      ),
    );

    const places = Array.from(container.querySelectorAll("[data-slot=pending]"), place => [...place.classList]);

    expect(places).toEqual([expect.arrayContaining(["h-[50vh]", "rounded-lg", "border", "border-input"])]);
    expect(screen.getByRole("status").textContent).toBe("Reading .env…");
    expect(container.querySelector<HTMLElement>("[data-slot=pending] > [aria-hidden=true]")?.style.animationDelay).toBe(
      "1000ms",
    );

    expect(container.querySelector(".cm-content")).toBeNull();
  });
});
