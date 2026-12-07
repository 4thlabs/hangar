import { undo } from "@codemirror/commands";
import { EditorSelection } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { act, cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { CodeEditor } from "#modules/common/ui/code-editor.tsx";

afterEach(cleanup);

/** The editor's element, and its view. */
function shownEditor(): { element: Element; view: EditorView } {
  const element = document.querySelector(".cm-editor");
  const view = element instanceof HTMLElement ? EditorView.findFromDOM(element) : null;

  if (!element || !view) {
    throw new Error("no editor shown");
  }

  return { element, view };
}

describe("CodeEditor", () => {
  it("opens another document in the same view, and brings one back with its text, its selection and its undo", () => {
    const changes: string[] = [];
    const onChange = (value: string) => changes.push(value);
    const { rerender } = render(<CodeEditor documentKey="a.yml" defaultValue={"alpha: 1\n"} onChange={onChange} />);
    const { element, view } = shownEditor();

    act(() => view.dispatch({ changes: { from: 0, insert: "# typed\n" }, userEvent: "input" }));
    act(() => view.dispatch({ selection: EditorSelection.cursor(3) }));

    rerender(<CodeEditor documentKey="b.yml" defaultValue={"beta: 2\n"} onChange={onChange} />);

    // The same view, its element kept, showing the other document.
    expect(shownEditor().element).toBe(element);
    expect(view.state.doc.toString()).toBe("beta: 2\n");

    // Its `defaultValue` read only when a document is first opened.
    rerender(<CodeEditor documentKey="a.yml" defaultValue={"ignored\n"} onChange={onChange} />);

    expect(shownEditor().element).toBe(element);
    expect(view.state.doc.toString()).toBe("# typed\nalpha: 1\n");
    expect(view.state.selection.main.head).toBe(3);
    // A swap is no change of the text: only what was typed was told.
    expect(changes).toEqual(["# typed\nalpha: 1\n"]);

    act(() => void undo(view));

    expect(view.state.doc.toString()).toBe("alpha: 1\n");
    expect(changes).toEqual(["# typed\nalpha: 1\n", "alpha: 1\n"]);
  });

  it("tells a change of the document shown to the last render's callback", () => {
    const told: string[] = [];
    const { rerender } = render(<CodeEditor documentKey="a.yml" defaultValue={"alpha: 1\n"} onChange={() => {}} />);

    rerender(
      <CodeEditor documentKey="b.yml" defaultValue={"beta: 2\n"} onChange={value => told.push(`b.yml ${value}`)} />,
    );

    const { view } = shownEditor();

    act(() => view.dispatch({ changes: { from: 0, insert: "# " }, userEvent: "input" }));

    expect(told).toEqual(["b.yml # beta: 2\n"]);
  });
});
