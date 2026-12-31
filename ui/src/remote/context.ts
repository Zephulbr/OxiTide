import { getContext, setContext } from "svelte";
import type { RemoteActions } from "./actions.svelte";
import type { RemoteApi } from "./api";
import type { Keys } from "./keys.svelte";
import type { Nav } from "./nav.svelte";
import type { Search } from "./search.svelte";
import type { Shell } from "./shell";
import type { Sources } from "./sources.svelte";
import type { RemoteStore } from "./store.svelte";

export interface Remote {
  api: RemoteApi;
  store: RemoteStore;
  actions: RemoteActions;
  sources: Sources;
  search: Search;
  keys: Keys;
}

/// The context key; exported so a page test can mount a page under a fake remote.
export const REMOTE_KEY = Symbol("oxitide-remote");

export function provideRemote(remote: Remote) {
  setContext(REMOTE_KEY, remote);
}

export function useRemote(): Remote {
  return getContext<Remote>(REMOTE_KEY);
}

/// What the tabs, the small player and the player share. A page does not need it: it links by address, and
/// `actions.go` and `actions.back` do the rest.
export interface Frame {
  nav: Nav;
  shell: Shell;
}

export const FRAME_KEY = Symbol("oxitide-remote-frame");

export function provideFrame(frame: Frame) {
  setContext(FRAME_KEY, frame);
}

export function useFrame(): Frame {
  return getContext<Frame>(FRAME_KEY);
}
