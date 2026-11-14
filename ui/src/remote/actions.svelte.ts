import { SvelteSet } from "svelte/reactivity";
import type { FavoriteChange, Playlist } from "../lib/api";
import { tidalDtoRef, tidalId, type Ref, type TrackRef } from "../lib/refs";
import type { RemoteApi } from "./api";
import { fromTrack, toPageInput, toQueueItem, type RowTrack } from "./convert";
import { hrefFor } from "./routes";
import { t } from "./i18n.svelte";

export interface SheetItem {
  label: string;
  icon: "list-plus" | "plus" | "heart" | "disc-3" | "music" | "radio" | "x";
  run: () => void | Promise<void>;
}

export interface Sheet {
  title: string;
  subtitle?: string;
  items: SheetItem[];
}

const MAX_TRACKS = 5000;

/// Shared row actions for every page: play, queue, favorites, playlists,
/// the per-row sheet, and the toast line. Favorites are keyed by ref; the
/// TIDAL-only writes convert with `tidalId`.
export class RemoteActions {
  toast = $state("");
  sheet = $state<Sheet | null>(null);
  readonly favTracks = new SvelteSet<Ref>();
  readonly favAlbums = new SvelteSet<Ref>();
  readonly favArtists = new SvelteSet<Ref>();
  private favoritesLoaded = false;
  private toastTimer: ReturnType<typeof setTimeout> | null = null;
  private playlists: Playlist[] | null = null;

  constructor(readonly api: RemoteApi) {}

  notify(text: string) {
    this.toast = text;
    if (this.toastTimer) clearTimeout(this.toastTimer);
    this.toastTimer = setTimeout(() => (this.toast = ""), 3500);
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
      this.notify("This source can't be favorited from the remote yet");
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

  async play(rows: RowTrack[], start = 0, shuffle = false) {
    if (rows.length === 0) return;
    const window = rows.slice(0, MAX_TRACKS);
    // `play_page_items` is TIDAL's route; another source's row has no payload.
    const playable = window.flatMap((row, index) => {
      const input = toPageInput(row);
      return input === null ? [] : [{ input, index }];
    });
    if (playable.length === 0) {
      this.notify("This list can't be played from the remote yet");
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

  async enqueue(rows: RowTrack[]) {
    try {
      await this.api.queueAdd(rows.slice(0, MAX_TRACKS).map(toQueueItem));
      this.notify(t("toast.queued", { count: rows.length }));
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

  /// The per-row menu (spec §6.5): queue, playlist, favorite, go to. The
  /// TIDAL-only entries are left out for another source's row.
  openTrack(row: RowTrack) {
    void this.ensureFavorites();
    const tidal = tidalId(row.trackId);
    const items: SheetItem[] = [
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
    if (row.albumId !== null) {
      const albumId = row.albumId;
      items.push({ label: t("menu.goToAlbum"), icon: "disc-3", run: () => go(hrefFor({ name: "album", id: albumId })) });
    }
    if (row.artistId !== null) {
      const artistId = row.artistId;
      items.push({ label: t("menu.goToArtist"), icon: "music", run: () => go(hrefFor({ name: "artist", id: artistId })) });
    }
    this.sheet = { title: row.title, subtitle: row.artist, items };
  }

  /// Owned playlists, then "add" (duplicates skipped by the PC).
  async pickPlaylist(rows: RowTrack[]) {
    const trackIds: number[] = [];
    for (const row of rows) {
      const id = tidalId(row.trackId);
      if (id !== null) trackIds.push(id);
    }
    if (trackIds.length === 0) {
      this.notify("Only TIDAL tracks can be added to a TIDAL playlist");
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
}

function go(href: string) {
  location.hash = href.slice(1);
}
