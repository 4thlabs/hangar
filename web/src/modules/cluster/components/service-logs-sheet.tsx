import { FileTextIcon } from "lucide-react";
import { getSwarmServiceLogsUrl } from "#libs/api";
import { LogsPanel } from "#modules/common/components/logs-panel.tsx";
import { Button } from "#modules/common/ui/button.tsx";
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
  SheetTrigger,
} from "#modules/common/ui/sheet.tsx";
import { m } from "#paraglide/messages.js";

type ServiceLogsSheetProps = {
  stack: string;
  /** The service's full name, `<stack>_<service>`. */
  service: string;
};

/**
 * A button that opens the live log of a service of `stack`, every task on every node, each line labelled with its task
 * and node: its last 200 lines, then followed, read only while the sheet is open.
 */
export function ServiceLogsSheet({ stack, service }: ServiceLogsSheetProps) {
  return (
    <Sheet>
      <SheetTrigger
        render={
          <Button variant="outline" size="xs" aria-label={m.cluster_sheet_logs_open({ service })}>
            <FileTextIcon data-icon="inline-start" />
            {service}
          </Button>
        }
      />
      <SheetContent className="data-[side=right]:w-full data-[side=right]:sm:w-[90vw] data-[side=right]:sm:max-w-7xl">
        <SheetHeader>
          <SheetTitle className="pr-8">{m.cluster_sheet_logs_title({ service })}</SheetTitle>
          <SheetDescription>{m.cluster_sheet_logs_context({ stack })}</SheetDescription>
        </SheetHeader>
        <div className="flex min-h-0 flex-1 flex-col gap-3 px-4 pb-4">
          <LogsPanel url={getSwarmServiceLogsUrl(stack, service)} />
        </div>
      </SheetContent>
    </Sheet>
  );
}
