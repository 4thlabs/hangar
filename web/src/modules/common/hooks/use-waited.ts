import { useState } from "react";

/**
 * Whether what a read shows had to be waited for: `isShown` false as the component mounted, kept for its life. What the
 * cache held already shows at once; what waited fades in (`FadeIn`). A read again later, a poll or a Retry, changes
 * nothing of it: a page or a card that waited once fades in what it shows next.
 */
export function useWaited(isShown: boolean): boolean {
  const [waited] = useState(!isShown);

  return waited;
}
