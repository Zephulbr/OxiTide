import { SvelteSet } from "svelte/reactivity";
import { api, type FavoriteRefs, type FavoriteTarget } from "./api";
import { errorMessage } from "./errors";
import { libraryErrorMessage } from "./localLibrary";
import { invalidatePager, removePagerItem } from "./pager.svelte";
import { refSource, tidalDtoRef, tidalId, type ArtistRef, type Ref, type TrackRef } from "./refs";
import { sources as appSources, type Sources } from "./sources.svelte";
import type { Toasts } from "./toasts.svelte";
import { t } from "./i18n.svelte";

/// Favorite state for the signed-in account and for every source that keeps
/// its own (V2-D12, V2-D20: keyed by ref). TIDAL's favorites are read and
/// written through its numeric commands; another source's go through the
/// generic `set_favorite`, and its set is read again whenever it settles.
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

/// How long a source that is still opening gets before its favorites are read again.
const OPENING_RETRY_MS = [1000, 3000, 9000];

function targetOf(kind: Kind, ref: Ref): FavoriteTarget {
  if (kind === "album") return { kind, ref };
  if (kind === "artist") return { kind, ref };
  return { kind: "track", ref };
}

/// Favorite state for the signed-in account. TIDAL's set is hydrated once per
/// session from `get_favorite_ids`; the other sources' sets are read on
/// settling. Toggles are optimistic and revert on failure. Failures surface as
/// persistent error toasts.
export function createFavorites(toasts: Toasts, source: Sources = appSources): Favorites {
  const tracks = new SvelteSet<TrackRef>();
  const albums = new SvelteSet<Ref>();
  const artists = new SvelteSet<Ref>();
  const pending = new Set<string>();
  /// Ids the user toggled this session; a hydration snapshot taken before the
  /// toggle must not override them.
  const touched = new Set<string>();
  /// Track refs unfavorited this session that a mounted list may still hold.
  const pendingRemovals = new Set<TrackRef>();
  /// The write count at each key's latest change. A read asked for before a
  /// change must not undo it.
  const changedAt = new Map<string, number>();
  let changes = 0;
  let hydrated = $state(false);
  let trackRevision = $state(0);
  let hydratePromise: Promise<void> | null = null;
  let generation = 0;
  const retries: ReturnType<typeof setTimeout>[] = [];

  function setOf(kind: Kind): SvelteSet<Ref> {
    if (kind === "album") return albums;
    if (kind === "artist") return artists;
    return tracks;
  }

  function markChanged(key: string) {
    changes += 1;
    changedAt.set(key, changes);
  }

  function writeFavorite(kind: Kind, ref: Ref, favorite: boolean): Promise<void> {
    const id = tidalId(ref);
    if (id === null) return api.setFavorite(targetOf(kind, ref), favorite);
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
    const set = setOf(kind);
    const key = `${kind}:${ref}`;
    if (pending.has(key)) return set.has(ref);
    const was = set.has(ref);
    const next = !was;
    if (next) set.add(ref);
    else set.delete(ref);
    pending.add(key);
    markChanged(key);
    const id = tidalId(ref);
    try {
      await writeFavorite(kind, ref, next);
      touched.add(key);
      if (kind === "track") {
        if (next) {
          if (id !== null) invalidatePager("favorites");
        } else {
          if (id !== null) removePagerItem("favorites", id);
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
      toasts.show(libraryErrorMessage(errorMessage(e)), { severity: "error" });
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
    markChanged(key);
    if (kind === "track") {
      if (favorite) {
        const id = tidalId(ref);
        if (id !== null) invalidatePager("favorites");
      } else {
        const id = tidalId(ref);
        if (id !== null) removePagerItem("favorites", id);
        pendingRemovals.add(ref);
        trackRevision += 1;
      }
    }
  }

  /// Re-reads one source's favorites after it settles. A re-found favorite
  /// changes its ref (V2-D12), so the read replaces that source's refs, except
  /// any changed since the read was asked for.
  async function refreshSource(key: string, attempt = 0): Promise<void> {
    const asked = changes;
    let refs: FavoriteRefs;
    try {
      refs = await api.getFavoriteRefs(key);
    } catch (e) {
      const message = errorMessage(e);
      if (message.includes("still opening")) {
        if (attempt < OPENING_RETRY_MS.length) {
          retries.push(setTimeout(() => void refreshSource(key, attempt + 1), OPENING_RETRY_MS[attempt]));
        }
        return;
      }
      toasts.show(libraryErrorMessage(message), { severity: "error" });
      return;
    }
    replaceSourceRefs(tracks, key, "track", refs.tracks, asked);
    replaceSourceRefs(albums, key, "album", refs.albums, asked);
    replaceSourceRefs(artists, key, "artist", refs.artists, asked);
  }

  function replaceSourceRefs<R extends Ref>(
    set: SvelteSet<R>,
    key: string,
    kind: Kind,
    next: readonly R[],
    asked: number,
  ) {
    const incoming = new Set<Ref>(next);
    const unchangedSince = (ref: Ref) => (changedAt.get(`${kind}:${ref}`) ?? 0) <= asked;
    for (const ref of [...set]) {
      if (refSource(ref) === key && !incoming.has(ref) && unchangedSince(ref)) set.delete(ref);
    }
    for (const ref of next) {
      if (unchangedSince(ref)) set.add(ref);
    }
  }

  function dropTidal<R extends Ref>(set: SvelteSet<R>) {
    for (const ref of [...set]) {
      if (refSource(ref) === "tidal") set.delete(ref);
    }
  }

  // A source that settles (a scan ends, or it comes up) is read again: its
  // favorites may have been re-found under new refs. TIDAL keeps hydrate().
  source.onChange(({ info, previousState, previousActivity }) => {
    if (info.kind === "tidal" || !info.caps.favorites) return;
    if (info.state === "disabled" || info.state === "needs_setup") return;
    if (info.activity.kind !== "none") return;
    if (previousActivity?.kind === "none" && previousState === info.state) return;
    void refreshSource(info.key);
  });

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
      dropTidal(tracks);
      dropTidal(albums);
      dropTidal(artists);
      touched.clear();
      pendingRemovals.clear();
      hydrated = false;
      trackRevision = 0;
    },
  };
}
