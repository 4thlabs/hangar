import { createFileRoute } from "@tanstack/react-router";
import { notificationsQueries } from "#modules/notifications/api/notifications-queries.ts";
import { NotFoundPage } from "#routes/_app/-not-found-page.tsx";
import { AppErrorPage } from "#routes/_app/-shell/app-error-page.tsx";
import { AppLayout } from "#routes/_app/-shell/app-layout.tsx";
import { useFollowChanges } from "#routes/_app/-shell/use-follow-changes.ts";

/**
 * The app's frame, the Waku version's `(app)/_layout.tsx`: a route with no path of its own, around every page but
 * `/login`, which needs a session as the Waku version's does.
 */
export const Route = createFileRoute("/_app")({
  beforeLoad: async ({ context }) => {
    await context.session.require();
  },
  // Warmed, not waited for (ADR 0002, rule 15), once the session is: the bell's list, which every page inside the frame
  // shows, starts before the frame renders, on a full load as after the sign-in. The client's default `staleTime` keeps
  // the read for the bell's own.
  loader: ({ context }) => {
    void context.queryClient.prefetchQuery(notificationsQueries.list());
  },
  component: AppFrame,
  // A session the server could not read, or a page that failed with no `errorComponent` of its own.
  errorComponent: AppErrorPage,
  // What a page inside the frame throws with `notFound()`; a path no page has is `$.tsx`'s.
  notFoundComponent: NotFoundPage,
});

/** The frame, and the one stream of the tab that says when what the page shows changed. */
function AppFrame() {
  useFollowChanges();

  return <AppLayout />;
}
