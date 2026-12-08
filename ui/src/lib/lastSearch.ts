import type { Route } from "./nav.svelte";

type ExploreRoute = Extract<Route, { name: "explore" }>;

/// Explore's last search this session (its query, type and scope). A route to
/// Explore with no query (the sidebar's Explore, Ctrl+F) opens it again, so
/// leaving Explore never loses a search; emptying the field forgets it. Kept in
/// memory only, never saved.
let last: ExploreRoute | null = null;

export const lastSearch = {
  get(): ExploreRoute | null {
    return last;
  },
  remember(route: ExploreRoute): void {
    last = route.q?.trim() ? { ...route } : null;
  },
  forget(): void {
    last = null;
  },
};
