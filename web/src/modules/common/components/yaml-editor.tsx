import { LazyCodeEditor } from "#modules/common/components/lazy-code-editor.tsx";
import { m } from "#paraglide/messages.js";

type YamlEditorProps = {
  /** The file the editor opens with: remount it, with a new `key`, to load another. */
  source: string;
  /** The size of the editor's box, which its place has while its code loads. */
  className: string;
  /** Told the file as it is typed, as a form's field takes it. */
  onChange: (source: string) => void;
  /** Why the file was refused, under the editor; none when `undefined`. */
  refusal: string | undefined;
};

/**
 * A YAML file edited in place, its value held by the caller's form. A refusal stays under the editor, not in a toast:
 * the server's reason, a field of `hangar.yml` or compose's complaint, may run over several lines.
 */
export function YamlEditor({ source, className, onChange, refusal }: YamlEditorProps) {
  return (
    <>
      <LazyCodeEditor
        defaultValue={source}
        label={m.common_editor_loading()}
        onChange={onChange}
        className={className}
      />
      {refusal !== undefined && (
        <pre role="alert" className="text-sm whitespace-pre-wrap text-destructive">
          {refusal}
        </pre>
      )}
    </>
  );
}
