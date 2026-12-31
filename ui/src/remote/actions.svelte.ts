import type { FavoriteTarget, QueueItem } from "../lib/api";
import type { IconName } from "../lib/components/Icon.svelte";
import { tidalId, type TrackRef } from "../lib/refs";
import { AddTo } from "./addTo.svelte";
import type { RemoteApi } from "./api";
import { fromTrack, toPageInput, toQueueItem, type RowTrack } from "./convert";
import { Hearts } from "./hearts.svelte";
import { hrefFor, oxitideRoute, type RemoteRoute } from "./routes";
import { remoteI18n, t } from "./i18n.svelte";
import type { Sources } from "./sources.svelte";

export interface SheetItem {
  label: string;
  /// Without one the words begin at the edge; null leaves its place empty.
  icon?: IconName | null;
  /// A second, muted line.
  detail?: string;
  disabled?: boolean;
  /// One of several, and whether it is the one in use: that one has a check at its end.
  chosen?: boolean;
  /// The heading over it, for the first of a group.
  group?: string;
  run: () => void | Promise<void>;
}

/// What it shows may be getters: then it is always what holds now.
export interface Sheet {
  title: string;
  readonly subtitle?: string;
  /// A few sentences under the title.
  text?: string;
  readonly items: SheetItem[];
  /// *Remote settings*: what this phone keeps for itself, instead of a list to choose from.
  settings?: boolean;
  /// Asks for a name, with `value` to begin with.
  name?: { label: string; value: string; max: number; run: (name: string) => void | Promise<void> };
}

/// What a message offers to do about it.
export interface ToastKey {
  label: string;
  run: () => void | Promise<void>;
}

const MAX_TRACKS = 5000;
/// The PC's own bound (`NAME_MAX_CHARS`).
const PLAYLIST_NAME_MAX = 200;

/// Shared row actions for every page: play, queue, hearts, playlists,
/// the per-row sheet, and the toast line.
export class RemoteActions {
  toast = $state("");
  toastKey = $state.raw<ToastKey | null>(null);
  sheet = $state.raw<Sheet | null>(null);
  readonly hearts: Hearts;
  private readonly addTo = new AddTo(this);
  /// One of OxiTide's own playlists was made here, or got more songs: a list of them is read again.
  playlistsRev = $state(0);
  private toastTimer: ReturnType<typeof setTimeout> | null = null;
  /// Opens an address of this page, and goes back one page. The shell puts its own in their place.
  go = (href: string) => {
    location.hash = href.slice(1);
  };
  back = () => history.back();

  constructor(
    readonly api: RemoteApi,
    readonly sources: Pick<Sources, "tidal" | "local"> = { tidal: true, local: true },
  ) {
    this.hearts = new Hearts(api, sources);
  }

  notify(text: string, key: ToastKey | null = null) {
    this.toast = text;
    this.toastKey = key;
    if (this.toastTimer) clearTimeout(this.toastTimer);
    // With something to press there has to be time to.
    this.toastTimer = setTimeout(() => (this.toast = ""), key ? 6000 : 3500);
  }

  async runToast() {
    const key = this.toastKey;
    this.toast = "";
    this.toastKey = null;
    await key?.run();
  }

  fail(error: unknown) {
    this.notify(error instanceof Error ? error.message : String(error));
  }

  async heart(target: FavoriteTarget) {
    try {
      const favorite = await this.hearts.toggle(target);
      this.notify(favorite ? t("toast.addedToCollection") : t("toast.removedFromCollection"));
    } catch (e) {
      this.fail(e);
    }
  }

  /// The PC takes at most `MAX_TRACKS` per call. A start past them moves the
  /// window to hold it, so the tapped track is still the one that plays.
  async play(rows: RowTrack[], start = 0, shuffle = false) {
    if (rows.length === 0) return;
    const from = start < MAX_TRACKS ? 0 : Math.min(start, rows.length - MAX_TRACKS);
    const window = rows.slice(from, from + MAX_TRACKS);
    start -= from;
    // Another source's rows (a Local list) have no TIDAL payload, and one of OxiTide's playlists says which of its
    // rows can play: they go to the PC as queue items, by ref, and the PC's own content filters apply there.
    const byRef = (row: RowTrack) => row.available !== undefined || (!row.input && tidalId(row.trackId) === null);
    if (window.some(byRef)) {
      await this.playByRef(window, start, shuffle);
      return;
    }
    // `play_page_items` is TIDAL's route; another source's row has no payload.
    const playable = window.flatMap((row, index) => {
      const input = toPageInput(row);
      return input === null ? [] : [{ input, index }];
    });
    if (playable.length === 0) {
      this.notify(t("toast.cantPlayList"));
      return;
    }
    const at = playable.findIndex((row) => row.index === Math.min(start, window.length - 1));
    try {
      await this.api.playPageItems(
        playable.map((row) => row.input),
        at < 0 ? 0 : at,
        shuffle,
      );
    } catch (e) {
      this.fail(e);
    }
  }

  /// Plays a list by ref (`play_tracks`). A row whose drive is away cannot play and
  /// is left out; `start` follows its row, or the next one that can play.
  private async playByRef(rows: RowTrack[], start: number, shuffle: boolean) {
    const playable = rows.filter((row) => row.available !== false);
    if (playable.length === 0) {
      this.notify(t("toast.noneAvailable"));
      return;
    }
    const wanted = Math.min(start, rows.length - 1);
    const at = playable.findIndex((row) => rows.indexOf(row) >= wanted);
    try {
      await this.api.playTracks(playable.map(toQueueItem), at < 0 ? playable.length - 1 : at, shuffle);
    } catch (e) {
      this.fail(e);
    }
  }

  async enqueue(rows: RowTrack[]) {
    const queued = rows.slice(0, MAX_TRACKS).filter((row) => row.available !== false);
    if (queued.length === 0) {
      this.notify(t("toast.noneAvailable"));
      return;
    }
    try {
      await this.api.queueAdd(queued.map(toQueueItem));
      this.notify(t("toast.queued", { count: queued.length }));
    } catch (e) {
      this.fail(e);
    }
  }

  /// Right after the current track, in order (`queue_play_next`).
  async playNext(rows: RowTrack[]) {
    const queued = rows.slice(0, MAX_TRACKS).filter((row) => row.available !== false);
    if (queued.length === 0) {
      this.notify(t("toast.noneAvailable"));
      return;
    }
    try {
      await this.api.queuePlayNext(queued.map(toQueueItem));
      const [only] = queued;
      const undo = { label: t("common.undo"), run: () => this.takeBack(only.trackId) };
      this.notify(t("toast.playsNext", { count: queued.length }), queued.length === 1 ? undo : null);
    } catch (e) {
      this.fail(e);
    }
  }

  /// Takes the track out again that was just put next. Only while it is still the row after the one that plays: by
  /// then another phone, or the PC, may have changed the queue.
  private async takeBack(track: TrackRef) {
    try {
      const { currentIndex } = await this.api.getState();
      const at = (currentIndex ?? -1) + 1;
      const { items } = await this.api.getQueuePage(at, 1);
      if (currentIndex === null || items[0]?.track_id !== track) return this.notify(t("toast.notNext"));
      await this.api.queueRemove(at);
      this.notify(t("toast.takenBack"));
    } catch (e) {
      this.fail(e);
    }
  }

  /// Takes row `index` out of the queue. *Undo* puts it back into its slot, as it was.
  async takeOut(index: number, item: QueueItem) {
    try {
      await this.api.queueRemove(index);
      this.notify(t("toast.takenBack"), { label: t("common.undo"), run: () => this.putBack(index, item) });
    } catch (e) {
      this.fail(e);
    }
  }

  private async putBack(index: number, item: QueueItem) {
    try {
      await this.api.queueInsert(index, [item]);
    } catch (e) {
      this.fail(e);
    }
  }

  /// What can be done with the whole queue. `more`: something comes after what plays.
  openQueue(more: boolean) {
    this.sheet = {
      title: t("tab.queue"),
      items: [
        { label: t("queue.save"), icon: "save", run: () => this.nameQueue() },
        { label: t("queue.clearNext"), icon: "trash-2", disabled: !more, run: () => this.confirmClear() },
      ],
    };
  }

  /// What plays goes on (RM2-D29).
  private confirmClear() {
    this.sheet = {
      title: t("queue.clearNextTitle"),
      text: t("queue.clearNextText"),
      items: [
        {
          label: t("queue.clearNext"),
          icon: "trash-2",
          run: () => this.api.queueClearNext().catch((e) => this.fail(e)),
        },
      ],
    };
  }

  private nameQueue() {
    const today = new Intl.DateTimeFormat(remoteI18n.locale, { day: "numeric", month: "short" }).format(new Date());
    this.sheet = {
      title: t("queue.saveTitle"),
      items: [],
      name: {
        label: t("queue.nameLabel"),
        value: t("queue.saveName", { date: today }),
        max: PLAYLIST_NAME_MAX,
        run: (name) => this.saveQueue(name),
      },
    };
  }

  private async saveQueue(name: string) {
    try {
      const made = await this.api.saveQueue(name);
      this.playlistsRev += 1;
      const route = oxitideRoute(made.id);
      const open = route && { label: t("common.open"), run: () => this.go(hrefFor(route)) };
      this.notify(t("toast.savedQueue", { playlist: made.name }), open);
    } catch (e) {
      this.fail(e);
    }
  }

  async radio(row: RowTrack) {
    const id = tidalId(row.trackId);
    if (id === null) return;
    try {
      const tracks = await this.api.getTrackRadio(id);
      await this.play(tracks.map(fromTrack));
    } catch (e) {
      this.fail(e);
    }
  }

  /// The per-row menu (spec §6.5): play next, queue, playlist, favorite, go
  /// to. The radio is left out for another source's row, and a file whose drive is away cannot play; the rest works
  /// for it. The player's own (`playing`) also has *Remote settings* (RM2-D17).
  openTrack(row: RowTrack, playing = false) {
    void this.hearts.ensure();
    const away = row.available === false;
    const target: FavoriteTarget = { kind: "track", ref: row.trackId };
    const { hearts } = this;
    const items: SheetItem[] = [
      { label: t("menu.playNext"), icon: "skip-forward", disabled: away, run: () => this.playNext([row]) },
      { label: t("menu.addToQueue"), icon: "list-plus", disabled: away, run: () => this.enqueue([row]) },
      { label: t("menu.addToPlaylist"), icon: "plus", run: () => this.pickPlaylist([row]) },
      {
        // They may still be on their way.
        get label() {
          return hearts.tracks.has(row.trackId) ? t("np.unfavorite") : t("np.favorite");
        },
        icon: "heart",
        run: () => this.heart(target),
      },
    ];
    if (tidalId(row.trackId) !== null) {
      items.push({ label: t("menu.trackRadio"), icon: "radio", run: () => this.radio(row) });
    }
    const albumRoute: RemoteRoute | null =
      row.albumRoute ?? (row.albumId !== null ? { name: "album", id: row.albumId } : null);
    if (albumRoute !== null) {
      items.push({ label: t("menu.goToAlbum"), icon: "disc-3", run: () => this.go(hrefFor(albumRoute)) });
    }
    const artistRoute: RemoteRoute | null =
      row.artistRoute ?? (row.artistId !== null ? { name: "artist", id: row.artistId } : null);
    if (artistRoute !== null) {
      items.push({ label: t("menu.goToArtist"), icon: "music", run: () => this.go(hrefFor(artistRoute)) });
    }
    if (playing) {
      items.push({ label: t("settings.title"), icon: "settings", run: () => this.openSettings() });
    }
    this.sheet = { title: row.title, subtitle: row.artist, items };
  }

  openSettings() {
    this.sheet = { title: t("settings.title"), items: [], settings: true };
  }

  /// One call carries at most `MAX_TRACKS` songs (the PC refuses more).
  pickPlaylist(rows: RowTrack[]) {
    return this.addTo.open(rows.slice(0, MAX_TRACKS));
  }

  async runSheet(item: Pick<SheetItem, "run">) {
    this.sheet = null;
    await item.run();
  }
}
