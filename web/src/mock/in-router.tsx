import { createRootRoute, createRouter, RouterContextProvider } from "@tanstack/react-router";
import type { ReactNode } from "react";

/** A router of no page, with the router's defaults: what a component that reads the router, as `Pending`, is given. */
const router = createRouter({ routeTree: createRootRoute() });

/** `ui` in the context of a router, for a test of a component that reads it but renders no route. */
export function inRouter(ui: ReactNode) {
  return <RouterContextProvider router={router}>{ui}</RouterContextProvider>;
}
