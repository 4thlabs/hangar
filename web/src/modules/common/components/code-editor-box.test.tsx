import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { CodeEditorBox } from "#modules/common/components/code-editor-box.tsx";
import { YamlEditor } from "#modules/common/components/yaml-editor.tsx";

afterEach(cleanup);

/** The `Pending` boxes added to the page since `observer` started, by the DOM's records of every commit. */
function pendingsAdded(observer: MutationObserver): Element[] {
  return observer
    .takeRecords()
    .flatMap(record => [...record.addedNodes])
    .filter(node => node instanceof Element)
    .flatMap(node => [
      ...(node.matches("[data-slot=pending]") ? [node] : []),
      ...node.querySelectorAll("[data-slot=pending]"),
    ]);
}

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

  it("keeps the editor's box, a Pending of the size given, its loader past the page's delay, while its file is read", () => {
    const { container } = render(
      <CodeEditorBox defaultValue={undefined} label="Reading .env…" onChange={() => {}} className="h-[50vh]" page />,
    );

    const places = Array.from(container.querySelectorAll("[data-slot=pending]"), place => [...place.classList]);

    expect(places).toEqual([expect.arrayContaining(["h-[50vh]", "rounded-lg", "border", "border-input"])]);
    expect(screen.getByRole("status").textContent).toBe("Reading .env…");
    // A part of the app editor, a page made only of parts: its loader waits the page's delay (#351).
    expect(screen.getByRole("status").classList.contains("delay-loader")).toBe(true);
    expect(container.querySelector(".cm-content")).toBeNull();
  });

  it("shows its loader at once by default, as a component's", () => {
    render(<CodeEditorBox defaultValue={undefined} label="Reading .env…" onChange={() => {}} className="h-[50vh]" />);

    expect(screen.getByRole("status").classList.contains("delay-loader")).toBe(false);
  });
});
