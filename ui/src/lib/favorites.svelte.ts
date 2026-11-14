import { SvelteSet } from "svelte/reactivity";
import { api } from "./api";
import { errorMessage } from "./errors";
import { invalidatePager, removePagerItem } from "./pager.svelte";
import { tidalDtoRef, tidalId, type ArtistRef, type Ref, type TrackRef } from "./refs";
import type { Toasts } from "./toasts.svelte";
import { t } from "./i18n.svelte";

/// Favorite state for the signed-in account (V2-D20: keyed by ref). The three
/// TIDAL-only writes take `tidalId(ref)`; a ref from another source has no
/// write path until the generic `set_favorite` arrives (V2-D26).
export interface Favorites {
  readonly hydrated: boolean;
  readonly trackRevision: number;
  hydrate(): Promise<void>;
  hasTrack(ref: TrackRef): boolean;
  hasAlbum(ref: Ref): boolean;
  hasArtist(ref: ArtistRef): boolean;
  /// Track ids a mounted favorites list should still drop: unfavorited this
  /// session, not re-favorited since, and currently loaded. The list is TIDAL
  /// rows, so the answer is TIDAL's numeric ids.
  pendingRemovalsToDrop(loaded: ReadonlySet<number>): number[];
  toggleTrack(ref: TrackRef): Promise<boolean | null>;
  toggleAlbum(ref: Ref): Promise<boolean | null>;
  toggleArtist(ref: ArtistRef): Promise<boolean | null>;
  /// A change made elsewhere (a paired phone, or echoed back from this window).
  applyExternal(kind: Kind, ref: Ref, favorite: boolean): void;
  reset(): void;
}

export type Kind = "track" | "album" | "artist";

/// Favorite state for the signed-in account. Hydrated once per session from
/// `get_favorite_ids`; toggles are optimistic and revert on failure. Failures
/// surface as persistent error toasts.
export function createFavorites(toasts: Toasts): Favorites {
  const tracks = new SvelteSet<TrackRef>();
  const albums = new SvelteSet<Ref>();
  const artists = new SvelteSet<Ref>();
  const pending = new Set<string>();
  /// Ids the user toggled this session; a hydration snapshot taken before the
  /// toggle must not override them.
  const touched = new Set<string>();
  /// Track refs unfavorited this session that a mounted list may still hold.
  const pendingRemovals = new Set<TrackRef>();
  let hydrated = $state(false);
  let trackRevision = $state(0);
  let hydratePromise: Promise<void> | null = null;
  let generation = 0;

  function setOf(kind: Kind): SvelteSet<Ref> {
    if (kind === "album") return albums;
    if (kind === "artist") return artists;
    return tracks;
  }

  function callToggle(kind: Kind, id: number, favorite: boolean): Promise<void> {
    if (kind === "album") return api.setFavoriteAlbum(id, favorite);
    if (kind === "artist") return api.setFavoriteArtist(id, favorite);
    return api.setFavoriteTrack(id, favorite);
  }

  async function hydrate(): Promise<void> {
    if (hydrated) return;
    if (hydratePromise) return hydratePromise;
    const gen = generation;
    hydratePromise = (async () => {
      try {
        const ids = await api.getFavoriteIds();
        if (gen !== generation) return;
        for (const id of ids.tracks) {
          const ref = tidalDtoRef(id);
          if (!touched.has(`track:${ref}`)) tracks.add(ref);
        }
        for (const id of ids.albums) {
          const ref = tidalDtoRef(id);
          if (!touched.has(`album:${ref}`)) albums.add(ref);
        }
        for (const id of ids.artists) {
          const ref = tidalDtoRef(id);
          if (!touched.has(`artist:${ref}`)) artists.add(ref);
        }
        hydrated = true;
      } catch (e) {
        if (gen !== generation) return;
        toasts.show(errorMessage(e), { severity: "error" });
      } finally {
        if (gen === generation) hydratePromise = null;
      }
    })();
    return hydratePromise;
  }

  async function toggle(kind: Kind, ref: Ref): Promise<boolean | null> {
    const id = tidalId(ref);
    if (id === null) return null;
    const set = setOf(kind);
    const key = `${kind}:${ref}`;
    if (pending.has(key)) return set.has(ref);
    const was = set.has(ref);
    const next = !was;
    if (next) set.add(ref);
    else set.delete(ref);
    pending.add(key);
    try {
      await callToggle(kind, id, next);
      touched.add(key);
      if (kind === "track") {
        if (next) {
          invalidatePager("favorites");
        } else {
          removePagerItem("favorites", id);
          pendingRemovals.add(ref);
          trackRevision += 1;
        }
      }
      // An unfavorite is a one-click loss (the row leaves the favorites list);
      // Undo favorites it again, now dated as just added.
      if (!next) {
        toasts.show(t("favorites.removed"), {
          severity: "success",
          action: {
            label: t("common.undo"),
            run: () => {
              if (!set.has(ref)) void toggle(kind, ref);
            },
          },
        });
      }
      return next;
    } catch (e) {
      if (was) set.add(ref);
      else set.delete(ref);
      toasts.show(errorMessage(e), { severity: "error" });
      return null;
    } finally {
      pending.delete(key);
    }
  }

  /// An in-flight local toggle owns its key; otherwise the remote value wins
  /// and is remembered so a stale hydration cannot undo it.
  function applyExternal(kind: Kind, ref: Ref, favorite: boolean) {
    const key = `${kind}:${ref}`;
    if (pending.has(key)) return;
    const set = setOf(kind);
    if (set.has(ref) === favorite) {
      touched.add(key);
      return;
    }
    if (favorite) set.add(ref);
    else set.delete(ref);
    touched.add(key);
    if (kind === "track") {
      if (favorite) {
        invalidatePager("favorites");
      } else {
        const id = tidalId(ref);
        if (id !== null) removePagerItem("favorites", id);
        pendingRemovals.add(ref);
        trackRevision += 1;
      }
    }
  }

  return {
    get hydrated() { return hydrated; },
    get trackRevision() { return trackRevision; },
    hydrate,
    hasTrack: (ref) => tracks.has(ref),
    hasAlbum: (ref) => albums.has(ref),
    hasArtist: (ref) => artists.has(ref),
    pendingRemovalsToDrop: (loaded) => {
      const out: number[] = [];
      for (const ref of pendingRemovals) {
        const id = tidalId(ref);
        if (id !== null && !tracks.has(ref) && loaded.has(id)) out.push(id);
      }
      return out;
    },
    toggleTrack: (ref) => toggle("track", ref),
    toggleAlbum: (ref) => toggle("album", ref),
    toggleArtist: (ref) => toggle("artist", ref),
    applyExternal,
    reset: () => {
      generation += 1;
      hydratePromise = null;
      tracks.clear();
      albums.clear();
      artists.clear();
      pending.clear();
      touched.clear();
      pendingRemovals.clear();
      hydrated = false;
      trackRevision = 0;
    },
  };
}
