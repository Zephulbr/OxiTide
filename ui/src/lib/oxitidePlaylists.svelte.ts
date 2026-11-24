import { listen } from "@tauri-apps/api/event";
import { api, OXITIDE_PLAYLISTS_CHANGED_EVENT, type OxitidePlaylist, type QueueItem } from "./api";
import { errorMessage } from "./errors";
import type { PlaylistRef } from "./refs";

/// A change the backend reported: the playlist's ref, or null when many may have
/// changed (a source's data was removed). `seq` counts reports, so an open page
/// can tell two reports of the same playlist apart.
export interface PlaylistsChange {
  readonly ref: PlaylistRef | null;
  readonly seq: number;
}

export interface OxitidePlaylists {
  /// Every playlist, the most recently changed first (the backend's order).
  readonly list: readonly OxitidePlaylist[];
  /// The first read has answered (or failed).
  readonly loaded: boolean;
  /// The last read's failure, empty when it succeeded.
  readonly error: string;
  /// The latest `oxitide_playlists_changed` report; `seq` is 0 before the first.
  readonly change: PlaylistsChange;
  get(id: PlaylistRef): OxitidePlaylist | undefined;
  /// Loads the list and listens for changes. Idempotent.
  start(): void;
  /// Reads the list again; reads that overlap run once more after the one in flight.
  refresh(): Promise<void>;
  /// Creates a playlist (its items become its entries), puts it first and answers it.
  create(name: string, description: string, items?: QueueItem[]): Promise<OxitidePlaylist>;
  /// Takes a changed playlist the backend answered into the list, first.
  apply(playlist: OxitidePlaylist): void;
  /// Drops a deleted playlist from the list.
  drop(id: PlaylistRef): void;
}

export interface OxitidePlaylistsDeps {
  load(): Promise<OxitidePlaylist[]>;
  listen(handler: (ref: PlaylistRef | null) => void): Promise<() => void>;
  create(name: string, description: string, items?: QueueItem[]): Promise<OxitidePlaylist>;
}

const defaultDeps: OxitidePlaylistsDeps = {
  load: () => api.oxitidePlaylists(),
  listen: (handler) =>
    listen<PlaylistRef | null>(OXITIDE_PLAYLISTS_CHANGED_EVENT, (event) => handler(event.payload ?? null)),
  create: (name, description, items) => api.oxitidePlaylistCreate(name, description, items),
};

/// The app's OxiTide playlists (V2-D21): the list the sidebar and the picker read,
/// kept in step by the backend's change event. Rows are not held here: an open
/// playlist page loads its own entries and reloads on `change`.
export function createOxitidePlaylists(deps: OxitidePlaylistsDeps = defaultDeps): OxitidePlaylists {
  let list = $state.raw<OxitidePlaylist[]>([]);
  let loaded = $state(false);
  let error = $state("");
  let change = $state.raw<PlaylistsChange>({ ref: null, seq: 0 });
  let started = false;
  let reading: Promise<void> | null = null;
  let again = false;

  function read(): Promise<void> {
    if (reading !== null) {
      again = true;
      return reading;
    }
    reading = deps
      .load()
      .then(
        (next) => {
          list = next;
          error = "";
        },
        (failure: unknown) => {
          error = errorMessage(failure);
        },
      )
      .then(() => {
        loaded = true;
        reading = null;
        if (again) {
          again = false;
          return read();
        }
      });
    return reading;
  }

  function apply(playlist: OxitidePlaylist) {
    list = [playlist, ...list.filter((entry) => entry.id !== playlist.id)];
  }

  return {
    get list() {
      return list;
    },
    get loaded() {
      return loaded;
    },
    get error() {
      return error;
    },
    get change() {
      return change;
    },
    get(id) {
      return list.find((entry) => entry.id === id);
    },
    start() {
      if (started) return;
      started = true;
      void deps
        .listen((ref) => {
          change = { ref, seq: change.seq + 1 };
          void read();
        })
        .catch(() => {});
      void read();
    },
    refresh: read,
    async create(name, description, items) {
      const made = await deps.create(name, description, items);
      apply(made);
      return made;
    },
    apply,
    drop(id) {
      list = list.filter((entry) => entry.id !== id);
    },
  };
}

/// The app's one list of OxiTide playlists. Nothing reads it before `start()`.
export const oxitidePlaylists: OxitidePlaylists = createOxitidePlaylists();
