import type { ReactNode } from "react";
import type { WidgetPlacement } from "#libs/api";
import { shownCard } from "#modules/common/api/follow-queries.ts";
import { QueryRegion } from "#modules/common/components/region.tsx";
import type { WidgetLook } from "#modules/widgets/helpers/widget-appearance.ts";
import { useServiceRead, type ServiceParts, type ServiceQuery } from "#modules/widgets/hooks/use-service-read.ts";
import { WidgetFailure, WidgetPending } from "./widget-states.tsx";
import { FollowedWidget } from "./widget.tsx";

type ServiceWidgetProps<Data, Failure, Params, Read> = {
  /** The service's read, from `servicesQueries`. */
  query: ServiceQuery<Data, Failure, Params>;
  placement: WidgetPlacement;
  /** What the card shows of the service, `as const satisfies` its params. */
  read: Read;
  look: WidgetLook;
  /** The card of the parts read, each part asked there. */
  children: (parts: ServiceParts<Data, Read>) => ReactNode;
};

/**
 * A widget that reads its service, in its own region: its frame and title while the parts come, its error when its
 * service did not answer, and its card once read, which renders the next answer when it threw on one. Each widget waits
 * for its own: a slow service holds its card alone. A card that has data keeps it when it is read again and that fails:
 * the server serves a card's last answer for ever, until it restarts. While the server's reloads of it fail, it keeps
 * that answer with its disconnected mark.
 */
export function ServiceWidget<Data extends object, Failure extends Error, Params extends object, Read extends Params>({
  query,
  placement,
  read,
  look,
  children,
}: ServiceWidgetProps<Data, Failure, Params, Read>) {
  const parts = useServiceRead(query, placement.key, read);
  const card = query(placement.key, read).meta?.followed;

  return (
    <FollowedWidget shown={card ? [shownCard(card)] : []}>
      <QueryRegion
        query={parts}
        fallback={<WidgetPending look={look} />}
        fade={false}
        failure={failure => <WidgetFailure look={look} {...failure} />}
      >
        {children}
      </QueryRegion>
    </FollowedWidget>
  );
}
