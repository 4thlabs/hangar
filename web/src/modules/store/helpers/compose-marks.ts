import { syntaxTree } from "@codemirror/language";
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

type MarksState = { marks: ServiceMarks | null; decorations: DecorationSet };

/** The dot of a mark, filled by how the service runs, hollow for one with no container. */
const dotClasses = {
  running: "bg-emerald-500",
  partial: "bg-amber-500",
  stopped: "bg-muted-foreground/60",
  unhealthy: "bg-destructive",
  missing: "border border-muted-foreground",
} satisfies Record<ProjectStatus | "missing", string>;

/** Replaces the marks with those of a new read of Docker, or of a new frame of its stats. */
export const setServiceMarks = StateEffect.define<ServiceMarks | null>();

/** A mark at the end of a service's line: a dot and a text. */
class ServiceMarkWidget extends WidgetType {
  constructor(
    readonly status: ProjectStatus | "missing",
    readonly text: string,
  ) {
    super();
  }

  // Compared by what they draw: a frame of the stats every second redraws only the marks whose text changed.
  override eq(other: ServiceMarkWidget) {
    return other.status === this.status && other.text === this.text;
  }

  override toDOM() {
    const mark = document.createElement("span");
    const dot = document.createElement("span");
    const text = document.createElement("span");

    mark.className = "ml-3 inline-flex items-center gap-1.5 px-1.5 font-sans text-xs text-muted-foreground";
    dot.className = cn("size-2 shrink-0 rounded-full", dotClasses[this.status]);
    dot.setAttribute("aria-hidden", "true");
    text.textContent = this.text;
    mark.append(dot, text);

    return mark;
  }
}

/**
 * The marks at the end of each service's line, starting with `initial`, then each set by {@link setServiceMarks}:
 * redrawn on each edit, each new set, and each step of the background parse.
 */
export function serviceMarksExtension(initial: ServiceMarks | null): Extension {
  return StateField.define<MarksState>({
    create: state => ({ marks: initial, decorations: decorations(state, initial) }),
    update: (value, transaction) => {
      const set = transaction.effects.findLast(effect => effect.is(setServiceMarks));
      const marks = set ? set.value : value.marks;
      const isTreeChanged = syntaxTree(transaction.startState) !== syntaxTree(transaction.state);

      if (!transaction.docChanged && !isTreeChanged && marks === value.marks) {
        return value;
      }

      return { marks, decorations: decorations(transaction.state, marks) };
    },
    provide: field => EditorView.decorations.from(field, value => value.decorations),
  });
}

/** The services declared at the top level of a compose file, in the order they are written. */
export function composeServiceKeys(state: EditorState): ComposeServiceKey[] {
  const root = syntaxTree(state).topNode.getChild("Document")?.getChild("BlockMapping");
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
function decorations(state: EditorState, marks: ServiceMarks | null): DecorationSet {
  if (!marks) {
    return Decoration.none;
  }

  const builder = new RangeSetBuilder<Decoration>();

  for (const key of composeServiceKeys(state)) {
    const mark = marks.get(key.name);
    const lineEnd = state.doc.lineAt(key.from).to;

    const widget = mark
      ? new ServiceMarkWidget(mark.status, mark.text)
      : new ServiceMarkWidget("missing", m.store_editor_not_created());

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
