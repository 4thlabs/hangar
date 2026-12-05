import { useQueries } from "@tanstack/react-query";
import { UnplugIcon } from "lucide-react";
import { followQueries, type Shown } from "#modules/common/api/follow-queries.ts";
import { Badge } from "#modules/common/ui/badge.tsx";
import { m } from "#paraglide/messages.js";

type DisconnectedMarkProps = {
  /** What the page or the card shows of the server's values. */
  shown: readonly Shown[];
  className?: string | undefined;
};

/**
 * A small mark beside a value whose source fails: shown while the server's last reload of any of `shown` failed, as
 * the page's follow stream says, the value kept as it was; gone at the first reload that succeeds.
 */
export function DisconnectedMark({ shown, className }: DisconnectedMarkProps) {
  const isFailing = useQueries({
    queries: shown.map(value => followQueries.of(value)),
    combine: results => results.some(result => result.data?.failing === true),
  });

  if (!isFailing) {
    return null;
  }

  return (
    <Badge variant="outline" role="status" title={m.common_follow_disconnected_description()} className={className}>
      <UnplugIcon aria-hidden="true" />
      {m.common_follow_disconnected()}
    </Badge>
  );
}
