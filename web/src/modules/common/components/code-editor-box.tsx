import { cn } from "cn";
import type { ComponentProps } from "react";
import { Pending } from "#modules/common/components/pending.tsx";
import { CodeEditor } from "#modules/common/ui/code-editor.tsx";

type CodeEditorBoxProps = Omit<ComponentProps<typeof CodeEditor>, "defaultValue"> & {
  /** What the editor opens with, `undefined` while it is read: its box then waits */
  defaultValue: string | undefined;
  /** The size of the editor's box, the same while it waits. */
  className: string;
  /** What the box says while it waits, as `Reading compose.yml…`. */
  label: string;
  /** A part of a page waiting for its first read, as the app editor's: its loader waits the page's delay. */
  page?: boolean;
};

/**
 * The YAML editor, and its box while its file is read: a `Pending` of the size the caller gives, so that nothing moves
 * when the editor comes. Its loader shows at once, as a component's, or past the page's delay with `page`, as the app
 * editor's, a page made only of parts (#351).
 *
 * CodeMirror is imported statically: it is in the chunks of the routes that edit a file, which the router fetches on a
 * link's hover and before it renders the route, so the editor renders in the commit that has its file, with no
 * Suspense and no fallback.
 */
export function CodeEditorBox({ defaultValue, label, page = false, ...props }: CodeEditorBoxProps) {
  return defaultValue === undefined ? (
    <EditorPending className={props.className} label={label} page={page} />
  ) : (
    <CodeEditor defaultValue={defaultValue} {...props} />
  );
}

type EditorPendingProps = {
  /** The size of the editor's box. */
  className: string;
  /** What the editor waits for. */
  label: string;
  /** Whether its loader waits the page's delay. */
  page: boolean;
};

/** The place of an editor while what it shows is read: its bordered box, of its size, a `Pending`. */
function EditorPending({ className, label, page }: EditorPendingProps) {
  return <Pending className={cn("rounded-lg border border-input", className)} label={label} page={page} />;
}
