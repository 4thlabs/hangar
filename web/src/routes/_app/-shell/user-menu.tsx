import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate, useRouter } from "@tanstack/react-router";
import { ChevronDownIcon, LogOutIcon, SettingsIcon } from "lucide-react";
import { authMutations, authQueries } from "#modules/auth/api/auth-queries.ts";
import { loginPath } from "#modules/auth/api/session.ts";
import { toastFailure } from "#modules/common/components/toast.ts";
import { mayLeave } from "#modules/common/helpers/may-leave.ts";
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
import { Spinner } from "#modules/common/ui/spinner.tsx";
import { m } from "#paraglide/messages.js";
import { UserAvatar } from "#routes/_app/-shell/user-avatar.tsx";

/** The signed-in user, their settings, and signing out. The page is English only: it has no language to pick. */
export function UserMenu() {
  const { data: user } = useQuery(authQueries.session());
  const navigate = useNavigate();
  const router = useRouter();
  const queryClient = useQueryClient();
  const logout = useMutation(authMutations.logout());

  if (!user) {
    return null;
  }

  /**
   * Asks first, as a page that holds unsaved work does, then signs out, then leaves for `/login` without asking again.
   * On Stay nothing is sent, and the user stays signed in; a sign-out that fails says why and leaves the page as it is.
   */
  async function handleSignOut() {
    if (!(await mayLeave(router.history, router.buildLocation({ to: loginPath }).publicHref))) {
      return;
    }

    try {
      await logout.mutateAsync();
    } catch (error) {
      toastFailure(m.common_shell_sign_out_failed(), error);

      return;
    }

    // Signed out now: what the user's pages read goes whether the page reaches `/login` or not.
    try {
      await navigate({ to: loginPath, replace: true, ignoreBlocker: true });
    } catch (error) {
      // Everything, as the page stayed where it was: its next read is a 401, which leads to `/login`.
      queryClient.clear();

      throw error;
    }

    // On `/login`, what it reads stays, its sign-in options maybe still on their way: only what no page observes goes.
    queryClient.removeQueries({ type: "inactive" });
    queryClient.getMutationCache().clear();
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
          <DropdownMenuItem
            variant="destructive"
            disabled={logout.isPending}
            closeOnClick={false}
            onClick={() =>
              void handleSignOut().catch((error: unknown) => console.error("Could not go to /login", error))
            }
          >
            {logout.isPending ? <Spinner /> : <LogOutIcon />}
            <span>{logout.isPending ? m.common_shell_signing_out() : m.common_shell_sign_out()}</span>
          </DropdownMenuItem>
        </DropdownMenuGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
