import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate, useRouter } from "@tanstack/react-router";
import { ChevronDownIcon, LogOutIcon, SettingsIcon } from "lucide-react";
import { useRef } from "react";
import { authMutations, authQueries } from "#modules/auth/api/auth-queries.ts";
import { loginPath } from "#modules/auth/api/session.ts";
import { toastFailure } from "#modules/common/components/toast.ts";
import { Button } from "#modules/common/ui/button.tsx";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "#modules/common/ui/dropdown-menu.tsx";
import { m } from "#paraglide/messages.js";
import { UserAvatar } from "#routes/_app/-shell/user-avatar.tsx";

/** The signed-in user, their settings, and signing out. The page is English only: it has no language to pick. */
export function UserMenu() {
  const { data: user } = useQuery(authQueries.session());
  const navigate = useNavigate();
  const router = useRouter();
  const queryClient = useQueryClient();
  const logout = useMutation(authMutations.logout());
  // Whether a sign-out waits for the page to go to `/login`: a page that keeps it, on Stay, leaves it waiting, and the
  // next sign-out waits with it rather than again.
  const isLeaving = useRef(false);

  if (!user) {
    return null;
  }

  /**
   * Goes to `/login` first, which a page that holds unsaved work asks about, then signs out once the page went there:
   * the user who stays on that page stays signed in. A navigation that goes anywhere else gives the sign-out up.
   */
  function handleSignOut() {
    if (isLeaving.current) {
      void navigate({ to: loginPath, replace: true });

      return;
    }

    const left = router.state.location.href;

    isLeaving.current = true;

    const stop = router.subscribe("onBeforeNavigate", ({ toLocation }) => {
      stop();
      isLeaving.current = false;

      if (toLocation.pathname === loginPath) {
        void signOut(left);
      }
    });

    void navigate({ to: loginPath, replace: true });
  }

  /**
   * Signs out, the page on its way to `/login`: the signed-in user's reads are dropped before it shows. A sign-out that
   * fails leaves the user signed in, so it says why, and the page goes back to `left`, the page they left, unless it has
   * left `/login` meanwhile.
   */
  async function signOut(left: string) {
    queryClient.clear();

    try {
      await logout.mutateAsync();
    } catch (error) {
      toastFailure(m.common_shell_sign_out_failed(), error);

      if (router.state.location.pathname === loginPath) {
        void router.navigate({ href: left, replace: true });
      }
    }
  }

  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        render={
          <Button
            className="cursor-pointer lg:h-9 lg:w-auto lg:gap-1.5 lg:px-2.5"
            variant="ghost"
            size="icon"
            aria-label={m.common_shell_user_menu({ name: user.name })}
          />
        }
      >
        <UserAvatar user={user} />
        <span className="hidden max-w-36 truncate lg:inline">{user.name}</span>
        <ChevronDownIcon data-icon="inline-end" className="hidden lg:block" />
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" sideOffset={6} className="min-w-56">
        <DropdownMenuGroup>
          <DropdownMenuLabel className="font-normal">
            <div className="flex items-center gap-2 px-1 py-1.5 text-left">
              <UserAvatar user={user} />
              <div className="grid flex-1 leading-tight">
                <span className="truncate font-medium text-foreground">{user.name}</span>
                <span className="truncate text-xs text-muted-foreground">{user.email}</span>
              </div>
            </div>
          </DropdownMenuLabel>
        </DropdownMenuGroup>
        <DropdownMenuSeparator />
        <DropdownMenuGroup>
          <DropdownMenuItem
            render={
              <Link to="/user/settings">
                <SettingsIcon />
                <span>{m.common_shell_user_settings()}</span>
              </Link>
            }
          />
        </DropdownMenuGroup>
        <DropdownMenuSeparator />
        <DropdownMenuGroup>
          <DropdownMenuItem variant="destructive" onClick={handleSignOut}>
            <LogOutIcon />
            <span>{m.common_shell_sign_out()}</span>
          </DropdownMenuItem>
        </DropdownMenuGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
