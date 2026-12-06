import { ensureSyntaxTree, syntaxTree } from "@codemirror/language";
import { RangeSetBuilder, StateEffect, StateField, type EditorState, type Extension } from "@codemirror/state";
import { Decoration, EditorView, WidgetType, type DecorationSet } from "@codemirror/view";
import { cn } from "cn";
import { m } from "#paraglide/messages.js";

/**
 * What a service's line ends with: how many of its containers run, their CPU and memory, a dash for a figure not
 * known yet, and the classes of a dot that says how the service runs.
 */
type ServiceMark = { count: string; cpu: string; memory: string; dotClassName: string };

/**
 * What the compose file's service lines end with, by service name. A service the file declares that is not in it has
 * no container: its line says so. The marks are `null` while Docker tells nothing, read or failed: no mark at all
 * then, rather than "not created" on every service of an app that may well run.
 */
export type ServiceMarks = ReadonlyMap<string, ServiceMark>;

/** A service declared under `services:`, and where its key starts. */
export type ComposeServiceKey = { name: string; from: number };

/** The marks, or `null` while there is nothing to tell, and what a click on one does. */
export type MarksSet = { marks: ServiceMarks | null; onSelect: (service: string) => void };

type MarksState = MarksSet & { decorations: DecorationSet };

/** The dot of a service with no container: hollow. */
const missingDotClassName = "border border-muted-foreground";

/** Replaces the marks with those of a new read of Docker, or of a new frame of its stats, and what a click does. */
export const setServiceMarks = StateEffect.define<MarksSet>();

/** How long a reveal may spend parsing the rest of the file, in milliseconds: a compose file takes far less. */
const revealParseBudget = 100;

/**
 * A mark at the end of a service's line: a dot and its figures, or "not created". A service with containers gets a
 * small button, which unfolds it where the page lists them; one with none has nothing to unfold, so its mark is plain
 * text. Its figures each have a width of their own, so that a frame of the stats moves none of them, within the
 * bound `toDOM` gives.
 */
class ServiceMarkWidget extends WidgetType {
  constructor(
    readonly service: string,
    /** Its figures, `null` for a service with no container */
    readonly figures: ServiceMark | null,
  ) {
    super();
  }

  // Compared by what they draw: a frame of the stats every second redraws only the marks whose figures changed.
  override eq(other: ServiceMarkWidget) {
    const [mine, theirs] = [this.figures, other.figures];

    return (
      other.service === this.service &&
      (mine === theirs ||
        (mine !== null &&
          theirs !== null &&
          mine.count === theirs.count &&
          mine.cpu === theirs.cpu &&
          mine.memory === theirs.memory &&
          mine.dotClassName === theirs.dotClassName))
    );
  }

  override toDOM(view: EditorView) {
    const { figures } = this;
    const mark = document.createElement(figures ? "button" : "span");
    const dot = document.createElement("span");
    const text = document.createElement("span");

    mark.className = cn(
      "ml-3 inline-flex items-center gap-1.5 rounded-sm px-1.5 font-sans text-xs text-muted-foreground",
      figures && "hover:bg-muted hover:text-foreground",
    );

    if (mark instanceof HTMLButtonElement) {
      mark.type = "button";
      mark.title = m.store_editor_view_service({ service: this.service });
      // What a click does now, read from the state: the page may have given another since this mark was drawn.
      mark.addEventListener("click", () => view.state.field(marksField).onSelect(this.service));
    }

    dot.className = cn("size-2 shrink-0 rounded-full", figures ? figures.dotClassName : missingDotClassName);
    dot.setAttribute("aria-hidden", "true");

    if (figures) {
      text.className = "tabular-nums";
      // Wide enough for `99/99`, `9,999.9%` and `1,023.9 MiB`: up to 99 containers of a service, about 100 cores busy,
      // and any size. Past that, rare for an app of the store, a figure grows its box and moves those after it.
      text.append(
        figure(figures.count, "min-w-[5ch]"),
        " · ",
        figure(figures.cpu, "min-w-[8ch]"),
        " · ",
        figure(figures.memory, "min-w-[11ch]"),
      );
    } else {
      text.textContent = m.store_editor_not_created();
    }

    mark.append(dot, text);

    return mark;
  }
}

/** A figure of a mark, right-aligned in a width of its own. */
function figure(value: string, widthClassName: string): HTMLSpanElement {
  const element = document.createElement("span");

  element.className = cn("inline-block text-right", widthClassName);
  element.textContent = value;

  return element;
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
    const lineEnd = state.doc.lineAt(key.from).to;
    const widget = new ServiceMarkWidget(key.name, marks.get(key.name) ?? null);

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
