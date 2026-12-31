import { render } from "@testing-library/svelte";
import { vi } from "vitest";
import type { SourceInfo } from "../lib/api";
import { RemoteActions } from "./actions.svelte";
import type { RemoteApi } from "./api";
import { FRAME_KEY, REMOTE_KEY, type Remote } from "./context";
import { Nav } from "./nav.svelte";
import { Search } from "./search.svelte";
import { Shell } from "./shell";
import { Sources } from "./sources.svelte";
import { RemoteStore } from "./store.svelte";

/// For tests only: what every page of the phone reads, over a PC that is not there.

/// The calls a test answers itself.
export type FakeApi = Partial<Record<keyof RemoteApi, unknown>>;

export function source(key: "tidal" | "local", state: SourceInfo["state"] = "ready"): SourceInfo {
  return {
    key,
    kind: key,
    name: key,
    state,
    activity: { kind: "none" },
    caps: { search: true, library: true, favorites: true, lyrics: false, artwork: false, tag_editing: false },
  };
}

export const TIDAL = source("tidal");
export const LOCAL = source("local");

/// What pages ask on the side. Without an answer they say less, which is not what is tested.
const onTheSide = (): FakeApi => ({
  getHistoryPage: async (offset: number, limit: number) => ({ items: [], total: 0, offset, limit }),
  libraryTracks: async () => ({ items: [], total: 0 }),
  getFavoriteIds: async () => ({ tracks: [], albums: [], artists: [], playlists: [] }),
  getCollectionItems: async () => [],
});

export function fakeRemote(api: FakeApi = {}, list: readonly SourceInfo[] | null = [TIDAL]): Remote {
  const full = { ...onTheSide(), ...api } as unknown as RemoteApi;
  const store = new RemoteStore({
    call: async () => {
      throw new Error("no rpc in tests");
    },
  });
  const sources = new Sources(full);
  sources.list = list;
  sources.asked = true;
  return { api: full, store, actions: new RemoteActions(full), sources, search: new Search(full, sources) };
}

/// A page by itself, under a fake PC with these sources.
export function mount(
  component: Parameters<typeof render>[0],
  api: FakeApi = {},
  props: Record<string, unknown> = {},
  list: readonly SourceInfo[] | null = [TIDAL],
) {
  const fake = fakeRemote(api, list);
  return { fake, ...render(component, { props, context: new Map<unknown, unknown>([[REMOTE_KEY, fake]]) }) };
}

/// Explore is the open tab, with the bottom of a phone of 384 × 800 under it.
export function onExplore(fake: Remote) {
  const nav = new Nav();
  nav.tab = "explore";
  const shell = new Shell();
  shell.empty = false;
  shell.resize({ width: 384, height: 800, base: 800 });
  shell.search.set(1);
  const context = new Map<unknown, unknown>([
    [REMOTE_KEY, fake],
    [FRAME_KEY, { nav, shell }],
  ]);
  return { nav, shell, context };
}

/// Chooses from the sheet that is open.
export function choose({ actions }: Pick<Remote, "actions">, label: string): Promise<void> {
  const item = actions.sheet?.items.find((it) => it.label === label);
  if (!item) throw new Error(`no “${label}” in ${actions.sheet?.items.map((it) => it.label).join(", ") ?? "no sheet"}`);
  return actions.runSheet(item);
}

/// jsdom's own page has no `localStorage` here. What the phone keeps is in the map.
export function keepsThings(): Map<string, string> {
  const kept = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => kept.get(key) ?? null,
    setItem: (key: string, value: string) => void kept.set(key, value),
  });
  return kept;
}
