import { useQuery } from "@tanstack/react-query";
import { createFileRoute, Link, useSearch } from "@tanstack/react-router";
import { PlusIcon } from "lucide-react";
import { FadeIn, Pending } from "#modules/common/components/pending.tsx";
import { describeError } from "#modules/common/helpers/error-message.ts";
import { searchByName } from "#modules/common/helpers/search-by-name.ts";
import { buttonVariants } from "#modules/common/ui/button.tsx";
import { storeQueries } from "#modules/store/api/store-queries.ts";
import { StoreAppCard } from "#modules/store/components/store-app-card.tsx";
import { StoreFilterMenu } from "#modules/store/components/store-filter-menu.tsx";
import { parseStoreFilters, validateStoreSearch } from "#modules/store/helpers/store-search.ts";
import { m } from "#paraglide/messages.js";

/** `/store`, the store's apps, filtered by its search. */
export const Route = createFileRoute("/_app/store/")({
  validateSearch: validateStoreSearch,
  staticData: { searchable: true },
  // Warmed, not waited for (ADR 0002, rule 15): the read of the URL's filters starts from a link's hover, and on a full
  // load before the page's code has come; a new filter starts its own. The client's default `staleTime` keeps it fresh
  // for 15 seconds, so that the page that mounts reads nothing again. `q` narrows by name in the page, and reads nothing.
  loaderDeps: ({ search }) => ({ filter: search.filter }),
  loader: ({ context, deps }) => {
    void context.queryClient.prefetchQuery(storeQueries.apps(parseStoreFilters(deps.filter)));
  },
  component: StorePage,
});

/** `/store`: the store's apps, the filters of the URL applied by the server, then its `q` by name. */
function StorePage() {
  const search = useSearch({ from: "/_app/store/" });
  const filters = parseStoreFilters(search.filter);
  const { data, error, isPending } = useQuery(storeQueries.apps(filters));
  const apps = searchByName(search.q ?? "", data?.apps ?? []);
  const total = (data?.counts.installed ?? 0) + (data?.counts.available ?? 0);

  return (
    <main>
      <title>{m.store_list_document_title()}</title>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h1 className="text-2xl font-semibold">{m.store_list_title()}</h1>
        <div className="flex items-center gap-2">
          <StoreFilterMenu counts={data?.counts} />
          <Link to="/store/new" className={buttonVariants({ variant: "outline" })}>
            <PlusIcon data-icon="inline-start" />
            {m.store_list_new_app()}
          </Link>
        </div>
      </div>
      <FadeIn>
        {error && <p className="text-sm text-destructive">{describeError(error)}</p>}
        {apps.length > 0 && (
          <div className="grid grid-cols-[repeat(auto-fill,minmax(9.5rem,1fr))] gap-3">
            {apps.map(app => (
              <StoreAppCard key={app.id} app={app} />
            ))}
          </div>
        )}
        {data && apps.length === 0 && (
          <p className="text-sm text-muted-foreground">
            {total === 0 ? m.store_list_empty() : m.store_list_no_results()}
          </p>
        )}
      </FadeIn>
      {isPending && <Pending className="h-40 w-full" label={m.store_list_loading()} page />}
    </main>
  );
}
