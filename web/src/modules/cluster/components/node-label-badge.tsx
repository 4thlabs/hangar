import { ServerIcon } from "lucide-react";
import { labelText } from "#modules/cluster/helpers/cluster-labels.ts";
import { Badge } from "#modules/common/ui/badge.tsx";
import { m } from "#paraglide/messages.js";

type NodeLabelBadgeProps = {
  name: string;
  value: string;
  /** `engine` for a label from the host's `daemon.json`, marked apart: only the host changes it. */
  source: "node" | "engine";
};

/** One label of a node, `key=value`, cut short rather than overflowing its card. */
export function NodeLabelBadge({ name, value, source }: NodeLabelBadgeProps) {
  const label = labelText(name, value);

  if (source === "node") {
    return (
      <Badge variant="secondary" className="max-w-full font-mono" title={label}>
        <span className="truncate">{label}</span>
      </Badge>
    );
  }

  return (
    <Badge variant="outline" className="max-w-full font-mono" title={m.cluster_labels_engine_title({ label })}>
      <ServerIcon data-icon="inline-start" aria-hidden />
      <span className="sr-only">{m.cluster_labels_engine_mark()}</span>
      <span className="truncate">{label}</span>
    </Badge>
  );
}
