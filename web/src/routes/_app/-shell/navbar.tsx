import { Link } from "@tanstack/react-router";
import { cn } from "cn";
import { SearchIcon, SettingsIcon } from "lucide-react";
import { useState } from "react";
import { Button } from "#modules/common/ui/button.tsx";
import { Tabs, TabsList, TabsTrigger } from "#modules/common/ui/tabs.tsx";
import { Tooltip, TooltipContent, TooltipTrigger } from "#modules/common/ui/tooltip.tsx";
import { NotificationsMenu } from "#modules/notifications/components/notifications-menu.tsx";
import { m } from "#paraglide/messages.js";
import { isNavigationActive, navigationCategories } from "#routes/_app/-shell/navigations.ts";
import { NavbarSearch } from "#routes/_app/-shell/searchbar.tsx";
import { NavbarSpotlight } from "#routes/_app/-shell/spotlight.tsx";
import { useCurrentPath } from "#routes/_app/-shell/use-current-path.ts";
import { UserMenu } from "#routes/_app/-shell/user-menu.tsx";

function Brand() {
  return (
    <Button
      variant="ghost"
      size="lg"
      // Taken out of the flow to sit at the centre of the bar on small screens, back in the
      // left-hand cluster from `sm` up. Cheaper than a second header laid out differently.
      className="absolute left-1/2 -translate-x-1/2 sm:static sm:translate-x-0"
      render={
        <Link to="/" aria-label={m.common_shell_home_link()}>
          <img src="/images/icon.png" alt="" className="size-7" />
          <span className="text-lg font-semibold">{m.common_shell_brand()}</span>
        </Link>
      }
    />
  );
}

function DesktopNavigation() {
  const path = useCurrentPath();

  const items = navigationCategories
    .filter(category => category.position !== "bottom")
    .flatMap(category => category.items);

  // The tab strip matches on equality, so it is handed the active href rather than the raw path:
  // `/apps/alpha` must still light up Apps. No item matches on `/settings` — that one is a button.
  const active = items.find(item => isNavigationActive(path, item.href))?.href ?? "";

  return (
    <nav className="hidden h-full sm:block" aria-label={m.common_shell_main_navigation()}>
      <Tabs value={active} className="h-full gap-0">
        <TabsList variant="line" className="h-full! gap-2 p-0">
          {items.map(item => (
            <TabsTrigger
              key={item.href}
              value={item.href}
              className="h-full! px-3 after:-bottom-px! after:bg-sidebar-ring!"
              render={
                <Link to={item.href} aria-current={active === item.href ? "page" : undefined} preload="intent">
                  {item.label()}
                </Link>
              }
            />
          ))}
        </TabsList>
      </Tabs>
    </nav>
  );
}

function SettingsButton() {
  const path = useCurrentPath();

  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <Button
            variant={isNavigationActive(path, "/settings") ? "secondary" : "ghost"}
            size="icon"
            className="hidden sm:inline-flex"
            render={
              <Link to="/settings" aria-label={m.common_navigation_settings()} preload="intent">
                <SettingsIcon />
              </Link>
            }
          />
        }
      />
      <TooltipContent>{m.common_navigation_settings()}</TooltipContent>
    </Tooltip>
  );
}

/**
 * The bar at the top of every page, with the search palette, the search field of the pages that have one, and the
 * notifications' bell. Its terminal comes with the issue of its area, in the place the Waku version gives it.
 */
export function AppNavbar() {
  // Below `md`, the field drops under the bar once the magnifier opens it; from `md` it sits in the bar.
  const [isSearchOpen, setSearchOpen] = useState(false);
  const searchFieldId = "navbar-search-field";

  const toggleSearch = () => {
    setSearchOpen(!isSearchOpen);

    if (!isSearchOpen) {
      // Once shown, on the next frame: a field still hidden takes no focus.
      requestAnimationFrame(() => document.getElementById(searchFieldId)?.focus());
    }
  };

  return (
    // Sticky, not fixed: it keeps its own height, so the page needs no top padding. Under the overlays' `z-50`, as the
    // tab bar.
    <header className="sticky top-0 z-40 shrink-0 border-b border-sidebar-border bg-sidebar text-sidebar-foreground [--background:var(--sidebar)] [--foreground:var(--sidebar-foreground)] [--input:var(--sidebar-border)] [--muted:var(--sidebar-accent)] [--ring:var(--sidebar-ring)] [--secondary:var(--sidebar-accent)] [--secondary-foreground:var(--sidebar-accent-foreground)]">
      {/*
        One grid for both layouts (a second tree would mount every control twice). `max-content` side tracks keep
        the nav off the search; the centre track is empty, and collapses, between `sm` and `md`.
      */}
      <div className="relative grid h-navbar grid-cols-[1fr_auto_1fr] items-center gap-2 px-2 sm:grid-cols-[minmax(max-content,1fr)_minmax(0,32rem)_minmax(max-content,1fr)] sm:gap-4 sm:px-4">
        <div className="col-start-1 flex h-full items-center justify-start gap-2">
          <Button
            variant="ghost"
            size="icon"
            className="md:hidden"
            aria-label={isSearchOpen ? m.common_shell_close_search() : m.common_shell_open_search()}
            aria-expanded={isSearchOpen}
            aria-controls="navbar-search"
            onClick={toggleSearch}
          >
            <SearchIcon />
          </Button>
          {/* On the left at every width: on a phone the right-hand cluster has no room left, the centred brand would
              cover it. */}
          <NavbarSpotlight />
          <Brand />
          <DesktopNavigation />
        </div>

        {/* One field at every width, placed rather than implied: below `md` it is out of the grid, under the bar
            once opened, and the right-hand cluster keeps its column. */}
        <div
          id="navbar-search"
          className={cn(
            "md:static md:col-start-2 md:block md:border-0 md:bg-transparent md:p-0",
            isSearchOpen ? "absolute inset-x-0 top-full z-40 border-b border-sidebar-border bg-sidebar p-2" : "hidden",
          )}
          onKeyDown={event => {
            if (event.key === "Escape") {
              setSearchOpen(false);
            }
          }}
        >
          <NavbarSearch id={searchFieldId} />
        </div>

        <div className="col-start-3 flex items-center justify-end gap-2">
          <NotificationsMenu />
          <SettingsButton />
          <UserMenu />
        </div>
      </div>
    </header>
  );
}
