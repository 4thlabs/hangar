/** The `Pending` boxes added to the page since `observer` started, by the DOM's records of every commit. */
export function pendingsAdded(observer: MutationObserver): Element[] {
  return observer
    .takeRecords()
    .flatMap(record => [...record.addedNodes])
    .filter(node => node instanceof Element)
    .flatMap(node => [
      ...(node.matches("[data-slot=pending]") ? [node] : []),
      ...node.querySelectorAll("[data-slot=pending]"),
    ]);
}
