import { getContext, setContext } from "svelte";
import type { RemoteActions } from "./actions.svelte";
import type { RemoteApi } from "./api";
import type { RemoteStore } from "./store.svelte";

export interface Remote {
  api: RemoteApi;
  store: RemoteStore;
  actions: RemoteActions;
}

/// The context key; exported so a page test can mount a page under a fake remote.
export const REMOTE_KEY = Symbol("oxitide-remote");

export function provideRemote(remote: Remote) {
  setContext(REMOTE_KEY, remote);
}

export function useRemote(): Remote {
  return getContext<Remote>(REMOTE_KEY);
}
