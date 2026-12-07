import { onTestFinished } from "vitest";

/** The `Pending` boxes in what a DOM record added, the added node itself and its descendants. */
function pendingsIn(records: readonly MutationRecord[]): Element[] {
  return records
    .flatMap(record => [...record.addedNodes])
    .filter(node => node instanceof Element)
    .flatMap(node => [
      ...(node.matches("[data-slot=pending]") ? [node] : []),
      ...node.querySelectorAll("[data-slot=pending]"),
    ]);
}

/**
 * Watches the page for `Pending` boxes, from now until the test ends, and returns what reads them: every box any commit
 * added since, gone again or not, each once. The DOM's records are read as they are delivered, and those not delivered
 * yet as the test reads them, so that none is lost to the wait between. Once: a record read late finds a box in the
 * node it added and in the box's own record.
 */
export function watchPendings(): () => Element[] {
  const added = new Set<Element>();
  const keep = (records: readonly MutationRecord[]) => pendingsIn(records).forEach(pending => added.add(pending));
  const observer = new MutationObserver(keep);

  observer.observe(document.body, { childList: true, subtree: true });
  onTestFinished(() => observer.disconnect());

  return () => {
    keep(observer.takeRecords());

    return [...added];
  };
}
