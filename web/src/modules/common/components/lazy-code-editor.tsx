import { cn } from "cn";
import { lazy, Suspense, type ComponentProps } from "react";
import { Pending } from "#modules/common/components/pending.tsx";
import type { CodeEditor as CodeEditorType } from "#modules/common/ui/code-editor.tsx";
import { m } from "#paraglide/messages.js";

/** CodeMirror, loaded with the first page that edits a file rather than with every page. */
const CodeEditor = lazy(async () => ({ default: (await import("#modules/common/ui/code-editor.tsx")).CodeEditor }));

type LazyCodeEditorProps = ComponentProps<typeof CodeEditorType> & {
  /** The size of the editor's box, which its place has while CodeMirror's code loads. */
  className: string;
};

/**
 * The YAML editor, its code loaded as it first shows. While it loads, its place is the editor's box, a `Pending` of
 * the size the caller gives, so that nothing moves when it comes.
 */
export function LazyCodeEditor(props: LazyCodeEditorProps) {
  return (
    <Suspense fallback={<EditorPending className={props.className} label={m.common_editor_loading()} />}>
      <CodeEditor {...props} />
    </Suspense>
  );
}

type EditorPendingProps = {
  /** The size of the editor's box. */
  className: string;
  /** What the editor waits for, as `Reading compose.yml…`. */
  label: string;
};

/** The place of an editor while what it shows is read or loaded: its bordered box, of its size, a `Pending`. */
export function EditorPending({ className, label }: EditorPendingProps) {
  return <Pending className={cn("rounded-lg border border-input", className)} label={label} />;
}
