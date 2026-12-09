import { indentLess, indentMore } from "@codemirror/commands";
import { yaml } from "@codemirror/lang-yaml";
import { HighlightStyle, indentUnit, syntaxHighlighting } from "@codemirror/language";
import { EditorState, type Extension, type StateEffect } from "@codemirror/state";
import { keymap, type Command } from "@codemirror/view";
import { tags } from "@lezer/highlight";
import { cn } from "cn";
import { basicSetup, EditorView } from "codemirror";
import { useEffectEvent, useLayoutEffect, useRef, type RefObject } from "react";

/** Colours from the app's tokens, so light and dark themes follow without a second theme. */
const theme = EditorView.theme({
  "&": { backgroundColor: "transparent", color: "var(--foreground)", fontSize: "13px" },
  "&.cm-focused": { outline: "none" },
  ".cm-content": { caretColor: "var(--foreground)", fontFamily: "var(--font-mono, monospace)" },
  ".cm-cursor": { borderLeftColor: "var(--foreground)" },
  ".cm-gutters": { backgroundColor: "var(--muted)", color: "var(--muted-foreground)", border: "none" },
  ".cm-activeLine, .cm-activeLineGutter": { backgroundColor: "color-mix(in oklch, var(--muted) 60%, transparent)" },
  "&.cm-focused .cm-selectionBackground, .cm-selectionBackground, ::selection": {
    backgroundColor: "color-mix(in oklch, var(--ring) 35%, transparent)",
  },
});

// ponytail: mid-tone hues readable on both backgrounds; Lezer's YAML only tells keys from values.
const highlight = HighlightStyle.define([
  { tag: tags.definition(tags.propertyName), color: "oklch(0.62 0.14 240)" },
  { tag: tags.string, color: "oklch(0.62 0.14 150)" },
  { tag: [tags.labelName, tags.typeName], color: "oklch(0.68 0.15 70)" },
  { tag: [tags.lineComment, tags.meta], color: "var(--muted-foreground)", fontStyle: "italic" },
]);

/**
 * Tab types the indent unit (spaces: YAML refuses tabs) at the cursor, or indents the selected
 * lines. Escape then Tab still leaves the editor, CodeMirror's own way out of a Tab-bound editor.
 */
const insertIndent: Command = view => {
  if (view.state.selection.ranges.some(range => !range.empty)) {
    return indentMore(view);
  }

  view.dispatch(view.state.replaceSelection(view.state.facet(indentUnit)), {
    scrollIntoView: true,
    userEvent: "input",
  });

  return true;
};

type CodeEditorProps = {
  /** The text of a document the first time it is opened: the editor owns it afterwards */
  defaultValue: string;
  /**
   * Which document is open. Another key opens another document in the same view, from `defaultValue`; a key opened
   * before comes back with its text, its selection, its undo history and its scroll. One document when omitted.
   */
  documentKey?: string;
  /** Told a document's text on each change, with its key: the document the change was made in, which a late one keeps */
  onChange: (value: string, documentKey: string) => void;
  className?: string;
  /** Added to the YAML setup of a document, read when it is first opened, like `defaultValue` */
  extensions?: Extension[];
  /** Holds the view while it is mounted, for a caller that dispatches to it */
  viewRef?: RefObject<EditorView | null>;
};

/** What a document left keeps until it is opened again: its state, and where it was scrolled. */
type LeftDocument = { state: EditorState; scroll: StateEffect<unknown> };

/** The document `view` shows, as it is left. */
function leftDocument(view: EditorView): LeftDocument {
  return { state: view.state, scroll: view.scrollSnapshot() };
}

/** A document's state: `doc`, the YAML setup and `extensions`, and `onChange` told each change of its text. */
function documentState(doc: string, extensions: Extension[], onChange: (value: string) => void): EditorState {
  return EditorState.create({
    doc,
    extensions: [
      basicSetup,
      keymap.of([{ key: "Tab", run: insertIndent, shift: indentLess }]),
      yaml(),
      theme,
      syntaxHighlighting(highlight),
      extensions,
      EditorView.updateListener.of(update => {
        if (update.docChanged) {
          onChange(update.state.doc.toString());
        }
      }),
    ],
  });
}

/**
 * A YAML editor, uncontrolled: one CodeMirror view for as long as it is mounted, and one `EditorState` per document
 * opened in it, `documentKey`. Another key swaps the view's state with `EditorView.setState`, CodeMirror's way to switch
 * files, so that the view and its element stay; the state left is kept, with its scroll, until its key comes back. They
 * are the documents the user opened, as a caller's drafts are, kept until the editor goes.
 */
export function CodeEditor({
  defaultValue,
  documentKey = "",
  onChange,
  className,
  extensions = [],
  viewRef,
}: CodeEditorProps) {
  const parent = useRef<HTMLDivElement>(null);
  // The last render's callback and ref, as the view is built once and its documents' listeners outlive a render.
  const changed = useEffectEvent((value: string, key: string) => onChange(value, key));

  const holdView = useEffectEvent((held: EditorView | null) => {
    if (viewRef) {
      viewRef.current = held;
    }
  });

  const view = useRef<EditorView | null>(null);
  // The document the view shows, and those left, by key.
  const shownKey = useRef(documentKey);
  const left = useRef(new Map<string, LeftDocument>());

  // The document of this render's key, as it was left or new from this render's text and extensions, now the one shown.
  const openDocument = useEffectEvent((): { state: EditorState; scroll: StateEffect<unknown> | null } => {
    const key = documentKey;
    const back = left.current.get(key);

    left.current.delete(key);
    shownKey.current = key;

    return back ?? { state: documentState(defaultValue, extensions, value => changed(value, key)), scroll: null };
  });

  // Before the paint, so that the frame that has the text shows it. Built again on the document of its key, as it was
  // left, when its effects come back (an `Activity` shown again).
  useLayoutEffect(() => {
    const element = parent.current;

    if (!element) {
      return;
    }

    // One map for as long as the editor is mounted, which the cleanup reads as it is.
    const leftDocuments = left.current;
    const { state, scroll } = openDocument();
    const built = new EditorView({ state, parent: element });

    if (scroll) {
      built.dispatch({ effects: scroll });
    }

    view.current = built;
    holdView(built);

    return () => {
      holdView(null);
      leftDocuments.set(shownKey.current, leftDocument(built));
      view.current = null;
      built.destroy();
    };
  }, []);

  // Before the paint, so that the frame that names another document shows it.
  useLayoutEffect(() => {
    const current = view.current;

    if (!current || shownKey.current === documentKey) {
      return;
    }

    left.current.set(shownKey.current, leftDocument(current));

    const { state, scroll } = openDocument();

    current.setState(state);

    if (scroll) {
      current.dispatch({ effects: scroll });
    }
  }, [documentKey]);

  return (
    <div
      ref={parent}
      className={cn(
        "overflow-hidden rounded-lg border border-input focus-within:border-ring focus-within:ring-3 focus-within:ring-ring/50 [&_.cm-editor]:h-full",
        className,
      )}
    />
  );
}
