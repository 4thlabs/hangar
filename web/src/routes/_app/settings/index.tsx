import { createFileRoute, useLocation, useNavigate } from "@tanstack/react-router";
import { keptUntilRead, pageRead } from "#modules/common/api/page-read.ts";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "#modules/common/ui/tabs.tsx";
import { settingsQueries } from "#modules/settings/api/settings-queries.ts";
import { ConfigSettingsCard } from "#modules/settings/components/config-settings-card.tsx";
import { EnvSettingsCard } from "#modules/settings/components/env-settings-card.tsx";
import { HangarUpdateCard } from "#modules/settings/components/hangar-update-card.tsx";
import { JobsSettingsCard } from "#modules/settings/components/jobs-settings-card.tsx";
import { StoreSettingsCard } from "#modules/settings/components/store-settings-card.tsx";
import { settingsLabels } from "#modules/settings/helpers/settings-labels.ts";
import { parseSettingsTab, settingsTabs, type SettingsTabId } from "#modules/settings/helpers/settings-tab.ts";
import { m } from "#paraglide/messages.js";

/** `/settings`, its tab in the hash. */
export const Route = createFileRoute("/_app/settings/")({
  // Awaited (ADR 0002, rule 15, as #356 amended it): the page it leaves stays until they are in, and a card shows its
  // own failure. The edited files, `.env.global` and `hangar.yml`, are read anew as the page opens, never from the
  // cache, and not on a link's hover. A tab changes the hash alone, which runs no loader. Blocking: after a hover, the
  // router would otherwise show the page its preload loaded at once, and run this loader again behind it, the files
  // not read yet. The files are kept in the cache until every read is in, so that the page mounts on them.
  loader: {
    handler: async ({ cause, context }) => {
      const reads = [
        pageRead(context.queryClient, settingsQueries.storeStatus()),
        pageRead(context.queryClient, settingsQueries.jobs()),
        pageRead(context.queryClient, settingsQueries.selfUpdate()),
      ];

      // A hover's run ends at once, its reads going on: a click during a run still going takes it over for its own,
      // which reads no file.
      if (cause === "preload") {
        return;
      }

      const env = settingsQueries.env();
      const config = settingsQueries.config();

      await keptUntilRead(context.queryClient, [env.queryKey, config.queryKey], () =>
        Promise.all([
          ...reads,
          pageRead(context.queryClient, env, { fresh: true }),
          pageRead(context.queryClient, config, { fresh: true }),
        ]),
      );
    },
    staleReloadMode: "blocking",
  },
  component: SettingsPage,
});

/**
 * `/settings`: the store, `.env.global`, `hangar.yml`, the server's jobs and Hangar's update of itself, a tab each, the
 * URL's hash saying which one is open.
 */
function SettingsPage() {
  const hash = useLocation({ select: location => location.hash });
  const navigate = useNavigate();

  return (
    <main>
      <title>{m.settings_page_document_title()}</title>
      <div>
        <h1 className="text-2xl font-semibold">{m.settings_page_title()}</h1>
        <p className="text-sm text-muted-foreground">{m.settings_page_description()}</p>
      </div>
      <Tabs
        value={parseSettingsTab(hash)}
        onValueChange={(tab: SettingsTabId) => void navigate({ to: "/settings", hash: tab, replace: true })}
        className="gap-6"
      >
        <TabsList className="self-center">
          {settingsTabs.map(tab => (
            <TabsTrigger key={tab} value={tab}>
              {settingsLabels.tabs[tab]()}
            </TabsTrigger>
          ))}
        </TabsList>
        {/* Every tab stays mounted, hidden but the one open: its reads are the page's, which the loader awaited, and
            what is typed in `.env.global` or `hangar.yml` survives a switch to another tab. */}
        <TabsContent value="store" keepMounted>
          <StoreSettingsCard />
        </TabsContent>
        <TabsContent value="env" keepMounted>
          <EnvSettingsCard />
        </TabsContent>
        <TabsContent value="config" keepMounted>
          <ConfigSettingsCard />
        </TabsContent>
        <TabsContent value="jobs" keepMounted>
          <JobsSettingsCard />
        </TabsContent>
        <TabsContent value="hangar" keepMounted>
          <HangarUpdateCard />
        </TabsContent>
      </Tabs>
    </main>
  );
}
