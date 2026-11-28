import { createFileRoute } from "@tanstack/react-router";
import { RenderRegion } from "#modules/common/components/region.tsx";
import { AppearanceSettingsCard } from "#modules/settings/components/appearance-settings-card.tsx";
import { m } from "#paraglide/messages.js";

/** `/user/settings`: the signed-in user's own settings, kept in their browser's cookies. */
export const Route = createFileRoute("/_app/user/settings")({
  component: UserSettingsPage,
});

/** The user's settings: the look of the site. The page is English only: it has no language to pick. */
function UserSettingsPage() {
  return (
    <main>
      <title>{m.settings_user_page_document_title()}</title>
      <div>
        <h1 className="text-2xl font-semibold">{m.settings_user_page_title()}</h1>
        <p className="text-sm text-muted-foreground">{m.settings_user_page_description()}</p>
      </div>
      {/* It reads nothing: a render that throws fails in its region, not the page. */}
      <RenderRegion failure={m.settings_appearance_failed()}>
        <AppearanceSettingsCard />
      </RenderRegion>
    </main>
  );
}
