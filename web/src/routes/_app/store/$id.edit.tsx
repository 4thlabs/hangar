import { useQuery } from "@tanstack/react-query";
import { createFileRoute, useParams } from "@tanstack/react-router";
import { useState } from "react";
import { ServicesPanel } from "#modules/apps/components/services-panel.tsx";
import { serviceMarks } from "#modules/apps/helpers/service-marks.ts";
import { useLiveProject } from "#modules/apps/hooks/use-live-project.ts";
import { dockerQueries } from "#modules/common/api/docker-queries.ts";
import { describeError } from "#modules/common/helpers/error-message.ts";
import { Alert, AlertDescription, AlertTitle } from "#modules/common/ui/alert.tsx";
import { storeQueries } from "#modules/store/api/store-queries.ts";
import { AppEditor } from "#modules/store/components/app-editor.tsx";
import { appName } from "#modules/store/helpers/app-name.ts";
import { composeFileName } from "#modules/store/helpers/compose-file.ts";
import { m } from "#paraglide/messages.js";

/**
 * `/store/$id/edit`, the editor of an app of the store. A page of its own beside `/store`, not a child rendered
 * inside it: the section has no layout route.
 */
export const Route = createFileRoute("/_app/store/$id/edit")({
  // Warmed, not waited for (ADR 0002, rule 15), on a link's hover as on the navigation: the store's apps, for the app's
  // name in the title before its files come, and the app as Docker runs it, for the services panel and the marks of
  // `compose.yml`, the read `useLiveProject` makes. Not its files, edited, read by the page alone. The stats are a
  // stream, which the page opens.
  loader: ({ context, params }) => {
    void context.queryClient.prefetchQuery(storeQueries.preloadedApps());
    void context.queryClient.prefetchQuery(dockerQueries.project(params.id));
  },
  component: EditAppPage,
});

/**
 * `/store/$id/edit`: every file of a store app, its `compose.yml` open first, and the app as Docker runs it, so that a
 * change to its `compose.yml` can be checked against what runs: its services under the file tree, and each one's mark
 * at the end of its line, both from one read and one stream of the stats. A row unfolds its service and shows it in
 * `compose.yml`; a mark unfolds its service in the panel and scrolls to it.
 */
function EditAppPage() {
  const { id } = useParams({ from: "/_app/store/$id/edit" });

  // Keyed: another app's editor starts over, its reads, its stats and the service unfolded included, as the route
  // stays mounted when only `$id` changes.
  return <EditApp key={id} id={id} />;
}

/** The editor of the app `id`, for as long as the page shows it. */
function EditApp({ id }: { id: string }) {
  // Shown from this mount's reads alone: a sync or an install may have changed the files since a page read them. Not
  // warmed by a loader, for the same reason. The editor opens once both reads are newer than what the cache held at
  // mount, as an edited file of the settings does: a read that fails then shows why, never a copy the cache still
  // held, which a save would write back; and a read again behind the editor that fails leaves it, and its drafts, as
  // they are. Not `isFetchedAfterMount`, which a failed read sets too. Its frame shows meanwhile, until a read fails.
  const opened = useQuery(storeQueries.files(id));
  const compose = useQuery(storeQueries.file(id, composeFileName));
  const [openedAt] = useState(opened.dataUpdatedAt);
  const [composeAt] = useState(compose.dataUpdatedAt);
  const isRead = opened.dataUpdatedAt > openedAt && compose.dataUpdatedAt > composeAt;

  const read = isRead && opened.data && compose.data ? { files: opened.data.files, initialFile: compose.data } : null;

  const hasFailed = opened.error !== null || compose.error !== null;
  // The name as the cache holds it before the files come, which the loader warms: the title is the id only without.
  const apps = useQuery(storeQueries.preloadedApps());
  const name = appName(id, opened.data, apps.data);
  const live = useLiveProject(id);
  // The service unfolded in the panel, and the last ones asked to be shown in `compose.yml` and in the panel: shared
  // by the panel's rows and the file's marks. A request is a new object each time, so that the same service asked
  // twice is shown twice.
  const [expanded, setExpanded] = useState<string | null>(null);
  const [revealedInFile, setRevealedInFile] = useState<{ service: string } | null>(null);
  const [revealedInPanel, setRevealedInPanel] = useState<{ service: string } | null>(null);

  /** A row unfolds its service and shows it in `compose.yml`, or folds it back. */
  const selectRow = (service: string) => {
    if (expanded === service) {
      setExpanded(null);

      return;
    }

    setExpanded(service);
    setRevealedInFile({ service });
  };

  /** A mark unfolds its service in the panel, and scrolls to its row, unfolded already or not. */
  const selectMark = (service: string) => {
    setExpanded(service);
    setRevealedInPanel({ service });
  };

  return (
    <main>
      <title>{m.store_editor_document_title({ name })}</title>
      <div className="flex flex-col gap-2">
        <h1 className="text-2xl font-semibold">{name}</h1>
        <p className="text-sm text-muted-foreground">
          The app's files, each checked before it is written: the <code>compose.yml</code> by{" "}
          <code>docker compose config</code>, and by <code>docker stack config</code> beside a{" "}
          <code>compose.swarm.yml</code>, the other <code>.yml</code> and <code>.yaml</code> files and the{" "}
          <code>.env</code> files by a read of their syntax. Those other files are changed in place: a container that
          mounts them sees the new content at once. Changes to the <code>compose.yml</code> apply the next time the app
          starts.
        </p>
      </div>
      {opened.error && <p className="text-sm text-destructive">{describeError(opened.error)}</p>}
      {!opened.error && compose.error && (
        <Alert variant="destructive">
          <AlertTitle>{m.store_editor_cannot_edit()}</AlertTitle>
          <AlertDescription>{describeError(compose.error)}</AlertDescription>
        </Alert>
      )}
      {(read || !hasFailed) && (
        <AppEditor
          id={id}
          read={read}
          aside={
            <ServicesPanel live={live} selection={{ expanded, revealed: revealedInPanel, onSelect: selectRow }} page />
          }
          serviceMarks={serviceMarks(live)}
          serviceLinks={{ revealed: revealedInFile, onMarkSelect: selectMark }}
        />
      )}
    </main>
  );
}
