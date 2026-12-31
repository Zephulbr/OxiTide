import { SvelteSet } from "svelte/reactivity";
import type { FavoriteChange, Playlist, RemoteCastDevice } from "../lib/api";
import { tidalDtoRef, tidalId, type Ref, type TrackRef } from "../lib/refs";
import type { RemoteApi } from "./api";
import { castFailure } from "./castText";
import { fromTrack, toPageInput, toQueueItem, type RowTrack } from "./convert";
import { hrefFor, type RemoteRoute } from "./routes";
import { t } from "./i18n.svelte";

export interface SheetItem {
  label: string;
  icon: "skip-forward" | "list-plus" | "plus" | "heart" | "disc-3" | "music" | "radio" | "x" | "speaker" | "settings" | "check";
  /// A second, muted line.
  detail?: string;
  disabled?: boolean;
  /// One of several, and whether it is the one in use.
  chosen?: boolean;
  run: () => void | Promise<void>;
}

export interface Sheet {
  title: string;
  subtitle?: string;
  items: SheetItem[];
  /// *Remote settings*: what this phone keeps for itself, instead of a list to choose from.
  settings?: boolean;
}

/// What a message offers to do about it.
export interface ToastKey {
  label: string;
  run: () => void | Promise<void>;
}

const MAX_TRACKS = 5000;

/// Shared row actions for every page: play, queue, favorites, playlists,
/// the per-row sheet, and the toast line. Favorites are keyed by ref; the
/// TIDAL-only writes convert with `tidalId`.
export class RemoteActions {
  toast = $state("");
  toastKey = $state.raw<ToastKey | null>(null);
  sheet = $state<Sheet | null>(null);
  readonly favTracks = new SvelteSet<Ref>();
  readonly favAlbums = new SvelteSet<Ref>();
  readonly favArtists = new SvelteSet<Ref>();
  /// The known devices from the last *Play on* (their names show while the PC looks
  /// again). Whether *Play on* is offered at all is `RemoteState.castAvailable`, which
  /// needs no browse (TC-D8: the PC browses only while the sheet asks).
  castDevices = $state<RemoteCastDevice[]>([]);
  private castCheck: Promise<RemoteCastDevice[]> | null = null;
  private favoritesLoaded = false;
  private toastTimer: ReturnType<typeof setTimeout> | null = null;
  private playlists: Playlist[] | null = null;
  /// Opens an address of this page, and goes back one page. The shell puts its own in their place.
  go = (href: string) => {
    location.hash = href.slice(1);
  };
  back = () => history.back();

  constructor(readonly api: RemoteApi) {}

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

  async ensureFavorites() {
    if (this.favoritesLoaded) return;
    this.favoritesLoaded = true;
    try {
      const ids = await this.api.getFavoriteIds();
      ids.tracks.forEach((id) => this.favTracks.add(tidalDtoRef(id)));
      ids.albums.forEach((id) => this.favAlbums.add(tidalDtoRef(id)));
      ids.artists.forEach((id) => this.favArtists.add(tidalDtoRef(id)));
    } catch {
      this.favoritesLoaded = false;
    }
  }

  private async toggle(
    set: SvelteSet<Ref>,
    ref: Ref,
    write: (id: number, fav: boolean) => Promise<void>,
  ) {
    const id = tidalId(ref);
    if (id === null) {
      this.notify(t("toast.cantFavorite"));
      return;
    }
    const favorite = !set.has(ref);
    if (favorite) set.add(ref);
    else set.delete(ref);
    try {
      await write(id, favorite);
      this.notify(favorite ? t("toast.addedToCollection") : t("toast.removedFromCollection"));
    } catch (e) {
      if (favorite) set.delete(ref);
      else set.add(ref);
      this.fail(e);
    }
  }

  /// Apply a heart changed elsewhere (the PC, another phone, or our own echo).
  applyFavorite({ kind, id, favorite }: FavoriteChange) {
    const set = kind === "album" ? this.favAlbums : kind === "artist" ? this.favArtists : this.favTracks;
    if (favorite) set.add(id);
    else set.delete(id);
  }

  toggleTrack(ref: TrackRef) {
    return this.toggle(this.favTracks, ref, (id, f) => this.api.setFavoriteTrack(id, f));
  }

  toggleAlbum(ref: Ref) {
    return this.toggle(this.favAlbums, ref, (id, f) => this.api.setFavoriteAlbum(id, f));
  }

  toggleArtist(ref: Ref) {
    return this.toggle(this.favArtists, ref, (id, f) => this.api.setFavoriteArtist(id, f));
  }

  /// The PC takes at most `MAX_TRACKS` per call. A start past them moves the
  /// window to hold it, so the tapped track is still the one that plays.
  async play(rows: RowTrack[], start = 0, shuffle = false) {
    if (rows.length === 0) return;
    const from = start < MAX_TRACKS ? 0 : Math.min(start, rows.length - MAX_TRACKS);
    const window = rows.slice(from, from + MAX_TRACKS);
    start -= from;
    // Another source's rows (a Local list) have no TIDAL payload: they go to the PC as
    // queue items, by ref, and the PC's own content filters apply there.
    if (window.some((row) => row.input === undefined && tidalId(row.trackId) === null)) {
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
  /// to. The TIDAL-only entries are left out for another source's row. The player's own (`playing`) also has
  /// *Remote settings* (RM2-D17).
  openTrack(row: RowTrack, playing = false) {
    void this.ensureFavorites();
    const tidal = tidalId(row.trackId);
    const items: SheetItem[] = [
      { label: t("menu.playNext"), icon: "skip-forward", run: () => this.playNext([row]) },
      { label: t("menu.addToQueue"), icon: "list-plus", run: () => this.enqueue([row]) },
    ];
    if (tidal !== null) {
      items.push(
        { label: t("menu.addToPlaylist"), icon: "plus", run: () => this.pickPlaylist([row]) },
        {
          label: this.favTracks.has(row.trackId) ? t("np.unfavorite") : t("np.favorite"),
          icon: "heart",
          run: () => this.toggleTrack(row.trackId),
        },
        { label: t("menu.trackRadio"), icon: "radio", run: () => this.radio(row) },
      );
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

  /// Owned playlists, then "add" (duplicates skipped by the PC). One call
  /// carries at most `MAX_TRACKS` ids (the PC refuses more).
  async pickPlaylist(all: RowTrack[]) {
    const rows = all.slice(0, MAX_TRACKS);
    const trackIds: number[] = [];
    for (const row of rows) {
      const id = tidalId(row.trackId);
      if (id !== null) trackIds.push(id);
    }
    if (trackIds.length === 0) {
      this.notify(t("toast.tidalOnlyPlaylist"));
      return;
    }
    try {
      this.playlists ??= (await this.api.getUserPlaylists()).filter((p) => p.owned);
    } catch (e) {
      this.fail(e);
      return;
    }
    if (this.playlists.length === 0) {
      this.notify(t("toast.noPlaylists"));
      return;
    }
    this.sheet = {
      title: t("menu.addToPlaylistTitle"),
      subtitle: rows.length === 1 ? rows[0].title : t("common.trackCount", { count: rows.length }),
      items: this.playlists.map((playlist) => ({
        label: playlist.title,
        icon: "plus",
        run: async () => {
          try {
            await this.api.addPlaylistTracks(playlist.uuid, trackIds);
            this.notify(t("toast.addedTo", { playlist: playlist.title }));
          } catch (e) {
            this.fail(e);
          }
        },
      })),
    };
  }

  async runSheet(item: SheetItem) {
    this.sheet = null;
    await item.run();
  }

  /// Asks the PC for the known devices (it browses for them for up to 5 s), joining a
  /// question already out.
  checkCast(): Promise<RemoteCastDevice[]> {
    if (this.castCheck) return this.castCheck;
    this.castCheck = (async () => {
      try {
        this.castDevices = await this.api.castDevices();
      } catch {
        // Refused (devices turned off since), or a PC without casting.
        this.castDevices = [];
      } finally {
        this.castCheck = null;
      }
      return this.castDevices;
    })();
    return this.castCheck;
  }

  /// *Play on* (TC-D12): the known devices, "Looking…" while the PC browses for them, then
  /// each found or not. While casting (`playing`: the device's name, as `castDevice`) the
  /// others: picking one moves playback there (T66).
  async playOn(playing: string | null = null) {
    const sheet = (items: SheetItem[]): Sheet => ({ title: t("cast.playOn"), subtitle: "TIDAL Connect", items });
    const others = (devices: RemoteCastDevice[]) => devices.filter((device) => device.name !== playing);
    const known = others(this.castDevices);
    const looking = sheet(
      known.length > 0
        ? known.map((device) => ({
            label: device.name,
            icon: "speaker",
            detail: t("cast.looking"),
            disabled: true,
            run: () => {},
          }))
        : [{ label: t("cast.looking"), icon: "speaker", disabled: true, run: () => {} }],
    );
    this.sheet = looking;
    // `this.sheet` is a proxy of `looking`; the proxy is what tells whether it still shows.
    const shown = this.sheet;
    const all = await this.checkCast();
    if (this.sheet !== shown) return;
    const devices = others(all);
    if (devices.length === 0) {
      this.sheet = null;
      this.notify(t(all.length > 0 ? "cast.noOther" : "cast.none"));
      return;
    }
    this.sheet = sheet(
      devices.map((device) => ({
        label: device.name,
        icon: "speaker",
        detail: t(device.found ? "cast.found" : "cast.notFound"),
        disabled: !device.found,
        run: () => this.castTo(device),
      })),
    );
  }

  async castTo(device: Pick<RemoteCastDevice, "id" | "name">) {
    this.notify(t("cast.connecting", { device: device.name }));
    try {
      await this.api.castTo(device.id);
    } catch (e) {
      this.notify(castFailure(e, device.name));
    }
  }

  async stopCast() {
    try {
      await this.api.stopCast();
    } catch {
      this.notify(t("cast.stopFailed"));
    }
  }
}
