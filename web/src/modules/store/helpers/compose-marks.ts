import { ensureSyntaxTree, syntaxTree } from "@codemirror/language";
import { RangeSetBuilder, StateEffect, StateField, type EditorState, type Extension } from "@codemirror/state";
import { Decoration, EditorView, WidgetType, type DecorationSet } from "@codemirror/view";
import { cn } from "cn";
import type { ProjectStatus } from "#libs/api";
import { m } from "#paraglide/messages.js";

/**
 * What the compose file's service lines end with, by service name: how each runs, and its text. A service the file
 * declares that is not in it has no container: its line says so. The marks are `null` while Docker tells nothing, read
 * or failed: no mark at all then, rather than "not created" on every service of an app that may well run.
 */
export type ServiceMarks = ReadonlyMap<string, { text: string; status: ProjectStatus }>;

/** A service declared under `services:`, and where its key starts. */
export type ComposeServiceKey = { name: string; from: number };

/** The marks, or `null` while there is nothing to tell, and what a click on one does. */
export type MarksSet = { marks: ServiceMarks | null; onSelect: (service: string) => void };

type MarksState = MarksSet & { decorations: DecorationSet };

/** The dot of a mark, filled by how the service runs, hollow for one with no container. */
const dotClasses = {
  running: "bg-emerald-500",
  partial: "bg-amber-500",
  stopped: "bg-muted-foreground/60",
  unhealthy: "bg-destructive",
  missing: "border border-muted-foreground",
} satisfies Record<ProjectStatus | "missing", string>;

/** Replaces the marks with those of a new read of Docker, or of a new frame of its stats, and what a click does. */
export const setServiceMarks = StateEffect.define<MarksSet>();

/** How long a reveal may spend parsing the rest of the file, in milliseconds: a compose file takes far less. */
const revealParseBudget = 100;

/**
 * A mark at the end of a service's line: a dot and a text. A service with containers gets a small button, which
 * unfolds it where the page lists them; one with none has nothing to unfold, so its mark is plain text.
 */
class ServiceMarkWidget extends WidgetType {
  constructor(
    readonly service: string,
    readonly status: ProjectStatus | "missing",
    readonly text: string,
  ) {
    super();
  }

  // Compared by what they draw: a frame of the stats every second redraws only the marks whose text changed.
  override eq(other: ServiceMarkWidget) {
    return other.service === this.service && other.status === this.status && other.text === this.text;
  }

  override toDOM(view: EditorView) {
    const isMissing = this.status === "missing";
    const mark = document.createElement(isMissing ? "span" : "button");
    const dot = document.createElement("span");
    const text = document.createElement("span");

    mark.className = cn(
      "ml-3 inline-flex items-center gap-1.5 rounded-sm px-1.5 font-sans text-xs text-muted-foreground",
      !isMissing && "hover:bg-muted hover:text-foreground",
    );

    if (mark instanceof HTMLButtonElement) {
      mark.type = "button";
      mark.title = m.store_editor_view_service({ service: this.service });
      // What a click does now, read from the state: the page may have given another since this mark was drawn.
      mark.addEventListener("click", () => view.state.field(marksField).onSelect(this.service));
    }

    dot.className = cn("size-2 shrink-0 rounded-full", dotClasses[this.status]);
    dot.setAttribute("aria-hidden", "true");
    text.textContent = this.text;
    mark.append(dot, text);

    return mark;
  }
}

/** The marks of the open file, redrawn on each edit, each new set, and each step of the background parse. */
const marksField = StateField.define<MarksState>({
  create: () => ({ marks: null, onSelect: () => {}, decorations: Decoration.none }),
  update: (value, transaction) => {
    const set = transaction.effects.findLast(effect => effect.is(setServiceMarks))?.value;
    const marks = set ? set.marks : value.marks;
    const onSelect = set ? set.onSelect : value.onSelect;
    const isTreeChanged = syntaxTree(transaction.startState) !== syntaxTree(transaction.state);

    if (!transaction.docChanged && !isTreeChanged && marks === value.marks) {
      return onSelect === value.onSelect ? value : { ...value, onSelect };
    }

    return { marks, onSelect, decorations: markDecorations(transaction.state, marks) };
  },
  provide: field => EditorView.decorations.from(field, value => value.decorations),
});

/**
 * The marks at the end of each service's line, starting with `initial`, then each set by {@link setServiceMarks}. A
 * click on a service's mark calls the `onSelect` of the last set.
 */
export function serviceMarksExtension(initial: MarksSet): Extension {
  return marksField.init(state => ({ ...initial, decorations: markDecorations(state, initial.marks) }));
}

/**
 * Puts the cursor on `service`'s key and scrolls to it, parsing the file to its end first, as one just opened may not
 * be. Focus stays where it is: a keyboard user unfolding a service from its row must not find Enter typing into the
 * file.
 *
 * @returns Whether the file declares `service`.
 */
export function revealService(view: EditorView, service: string): boolean {
  const { state } = view;
  const tree = ensureSyntaxTree(state, state.doc.length, revealParseBudget) ?? undefined;
  const key = composeServiceKeys(state, tree).find(candidate => candidate.name === service);

  if (!key) {
    return false;
  }

  view.dispatch({ selection: { anchor: key.from }, effects: EditorView.scrollIntoView(key.from, { y: "center" }) });

  return true;
}

/** The services declared at the top level of a compose file, in the order they are written. */
export function composeServiceKeys(state: EditorState, tree = syntaxTree(state)): ComposeServiceKey[] {
  const root = tree.topNode.getChild("Document")?.getChild("BlockMapping");
  const servicesPair = root?.getChildren("Pair").find(pair => keyName(state, pair.getChild("Key")) === "services");
  const services = servicesPair?.getChild("BlockMapping");

  if (!services) {
    return [];
  }

  return services.getChildren("Pair").flatMap(pair => {
    const key = pair.getChild("Key");
    const name = keyName(state, key);

    return key && name ? [{ name, from: key.from }] : [];
  });
}

/** The marks of `state`'s services, at the end of each one's key line. */
function markDecorations(state: EditorState, marks: ServiceMarks | null): DecorationSet {
  if (!marks) {
    return Decoration.none;
  }

  const builder = new RangeSetBuilder<Decoration>();

  for (const key of composeServiceKeys(state)) {
    const mark = marks.get(key.name);
    const lineEnd = state.doc.lineAt(key.from).to;

    const widget = mark
      ? new ServiceMarkWidget(key.name, mark.status, mark.text)
      : new ServiceMarkWidget(key.name, "missing", m.store_editor_not_created());

    builder.add(lineEnd, lineEnd, Decoration.widget({ widget, side: 1 }));
  }

  return builder.finish();
}

/** A key's name, without the quotes a quoted key is written with. */
function keyName(state: EditorState, key: { from: number; to: number } | null): string | null {
  if (!key) {
    return null;
  }

  return state.sliceDoc(key.from, key.to).replace(/^(["'])(.*)\1$/, "$2");
}
