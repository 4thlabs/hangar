import { cn } from "cn";
import { lazy, Suspense, type ComponentProps } from "react";
import { Pending } from "#modules/common/components/pending.tsx";
import type { CodeEditor as CodeEditorType } from "#modules/common/ui/code-editor.tsx";

/** CodeMirror, loaded with the first page that edits a file rather than with every page. */
const CodeEditor = lazy(async () => ({ default: (await import("#modules/common/ui/code-editor.tsx")).CodeEditor }));

type LazyCodeEditorProps = Omit<ComponentProps<typeof CodeEditorType>, "defaultValue"> & {
  /** What the editor opens with, `undefined` while it is read: its box then waits, as while CodeMirror's code loads */
  defaultValue: string | undefined;
  /** The size of the editor's box, the same while it waits. */
  className: string;
  /** What the box says while it waits, as `Reading compose.yml…`. */
  label: string;
};

/**
 * The YAML editor, its code loaded as it first shows. Its box is the one place of every wait, the file's read and
 * CodeMirror's code: a `Pending` of the size the caller gives, so that nothing moves when the editor comes.
 *
 * While `defaultValue` is `undefined`, the box is its content, not Suspense's fallback. A caller that defers the
 * switch to a source (`useDeferredValue`) keeps that same box, and its loader's delay, until the code is there: an
 * urgent switch would hide it for the fallback, another node.
 */
export function LazyCodeEditor({ defaultValue, label, ...props }: LazyCodeEditorProps) {
  const pending = <EditorPending className={props.className} label={label} />;

  return (
    <Suspense fallback={pending}>
      {defaultValue === undefined ? pending : <CodeEditor defaultValue={defaultValue} {...props} />}
    </Suspense>
  );
}

type EditorPendingProps = {
  /** The size of the editor's box. */
  className: string;
  /** What the editor waits for. */
  label: string;
};

/** The place of an editor while what it shows is read or loaded: its bordered box, of its size, a `Pending`. */
function EditorPending({ className, label }: EditorPendingProps) {
  return <Pending className={cn("rounded-lg border border-input", className)} label={label} />;
}
