import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { LazyCodeEditor } from "#modules/common/components/lazy-code-editor.tsx";
import { YamlEditor } from "#modules/common/components/yaml-editor.tsx";

afterEach(cleanup);

// jsdom applies no CSS: these check the classes. The editor's code is loaded once per file, so the one test renders
// both editors before it is.
describe("LazyCodeEditor", () => {
  it("keeps the editor's box, a Pending of the size given, while its code loads, then shows the editor", async () => {
    const { container } = render(
      <>
        <YamlEditor source="level: debug\n" className="h-[60vh]" onChange={() => {}} refusal={undefined} />
        <LazyCodeEditor defaultValue="services: {}\n" onChange={() => {}} className="h-[65vh]" />
      </>,
    );

    const places = Array.from(container.querySelectorAll("[data-slot=pending]"), place => [...place.classList]);

    expect(places).toEqual([
      expect.arrayContaining(["h-[60vh]", "rounded-lg", "border", "border-input"]),
      expect.arrayContaining(["h-[65vh]", "rounded-lg", "border", "border-input"]),
    ]);

    expect(screen.getAllByRole("status").map(loader => loader.textContent)).toEqual([
      "Loading the editor…",
      "Loading the editor…",
    ]);

    expect(
      Array.from(container.querySelectorAll("[data-slot=spinner]")).filter(
        spinner => !spinner.closest("[data-slot=pending]"),
      ),
    ).toEqual([]);

    await waitFor(() => expect(container.querySelectorAll(".cm-content")).toHaveLength(2));
    expect(container.querySelector(".cm-content")?.textContent).toContain("level: debug");
    expect(container.querySelector("[data-slot=pending]")).toBeNull();
  });
});
