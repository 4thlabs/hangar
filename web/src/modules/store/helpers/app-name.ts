import type { AppFileList, StoreApps } from "#libs/api";

/**
 * The name the editor of the app `id` shows: its files' read gives it, else the store's apps, as the cache may hold
 * them before the files come, else the id.
 */
export function appName(id: string, files: AppFileList | undefined, apps: StoreApps | undefined): string {
  return files?.app.name ?? apps?.apps.find(app => app.id === id)?.name ?? id;
}
