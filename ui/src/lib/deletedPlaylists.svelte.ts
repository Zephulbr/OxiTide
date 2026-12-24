import { listen } from "@tauri-apps/api/event";
import { api, OXITIDE_PLAYLISTS_CHANGED_EVENT, type DeletedPlaylist } from "./api";
import { errorMessage } from "./errors";

/// The OxiTide playlists in Recently deleted (BK-D18). A list of its own beside
/// `oxitidePlaylists`: only the sidebar's row and the page read it, and the event every
/// playlist write ends with keeps it in step.
export interface DeletedPlaylists {
  /// The latest deletion first.
  readonly list: readonly DeletedPlaylist[];
  readonly loaded: boolean;
  /// The last read's failure, empty when it succeeded.
  readonly error: string;
  /// Loads the list and listens for changes. Idempotent.
  start(): void;
  refresh(): Promise<void>;
}

export interface DeletedPlaylistsDeps {
  load(): Promise<DeletedPlaylist[]>;
  listen(handler: () => void): Promise<() => void>;
}

const defaultDeps: DeletedPlaylistsDeps = {
  load: async () => api.oxitidePlaylistsDeleted(),
  listen: (handler) => listen(OXITIDE_PLAYLISTS_CHANGED_EVENT, handler),
};

export function createDeletedPlaylists(deps: DeletedPlaylistsDeps = defaultDeps): DeletedPlaylists {
  let list = $state.raw<DeletedPlaylist[]>([]);
  let loaded = $state(false);
  let error = $state("");
  let started = false;
  /// Reads overlap when changes come quickly: only the latest one's answer counts.
  let reads = 0;

  async function read() {
    const mine = ++reads;
    try {
      const next = await deps.load();
      if (mine !== reads) return;
      list = next;
      error = "";
    } catch (e) {
      if (mine === reads) error = errorMessage(e);
    }
    loaded = true;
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
    start() {
      if (started) return;
      started = true;
      void deps.listen(() => void read()).catch(() => {});
      void read();
    },
    refresh: read,
  };
}

/// The app's one list of them. Nothing reads it before `start()`.
export const deletedPlaylists: DeletedPlaylists = createDeletedPlaylists();
