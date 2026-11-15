import { api } from "./api";
import type { CardTarget } from "./cardActions";
import { loadTracks } from "./collectionTracks";
import { tidalId, type TrackRef } from "./refs";
import { trackRowFromTidal, trackRows, type TrackRow } from "./rows";
import { t, type MessageKey } from "./i18n.svelte";

/// Where a drag started, for the refusal rules: a table only reorders its own
/// rows, and nothing is added back to the playlist it came from.
export interface DragSourceRef {
  tableId?: string;
  playlistId?: string;
}

/// What a drag carries (drag-to-playlist spec §6.2). Collections and lone
/// track ids resolve to tracks only on drop (DD-D3).
export type DragPayload =
  | { kind: "tracks"; tracks: TrackRow[]; source?: DragSourceRef }
  /// `queueIndex`: a queue row dragged out of the rail, so dropping it back
  /// on the rail moves that row instead of queueing a copy.
  | { kind: "track-id"; id: TrackRef; title: string; cover?: string | null; queueIndex?: number }
  | { kind: "collection"; target: CardTarget; cover?: string | null };

const COLLECTION_NOUN: Record<CardTarget["kind"], MessageKey> = {
  album: "route.album",
  playlist: "route.playlist",
  mix: "route.mix",
};

/// The ghost's label: the track or collection name, or a count.
export function payloadLabel(payload: DragPayload): string {
  switch (payload.kind) {
    case "tracks":
      if (payload.tracks.length === 1) return payload.tracks[0].title;
      return t("common.trackCount", { count: payload.tracks.length });
    case "track-id":
      return payload.title;
    case "collection":
      return payload.target.title || t(COLLECTION_NOUN[payload.target.kind]);
  }
}

/// Cover ids for the ghost thumbs (up to two, for the stacked look).
export function payloadCovers(payload: DragPayload): (string | null)[] {
  switch (payload.kind) {
    case "tracks":
      return payload.tracks.slice(0, 2).map((t) => t.art ?? null);
    case "track-id":
    case "collection":
      return [payload.cover ?? null];
  }
}

/// How many tracks the payload holds, when known before resolving.
export function payloadCount(payload: DragPayload): number | null {
  if (payload.kind === "tracks") return payload.tracks.length;
  if (payload.kind === "track-id") return 1;
  return null;
}

/// The playlist the payload came from, if any: a playlist's rows, or the
/// playlist itself dragged from a card.
export function payloadSourcePlaylist(payload: DragPayload): string | null {
  if (payload.kind === "tracks") return payload.source?.playlistId ?? null;
  if (payload.kind === "collection" && payload.target.kind === "playlist") return payload.target.id;
  return null;
}

/// The table a track drag started in, for in-table reorder.
export function payloadSourceTable(payload: DragPayload): string | null {
  return payload.kind === "tracks" ? (payload.source?.tableId ?? null) : null;
}

/// The payload's tracks, fetched now for collections and lone track ids. A
/// lone ref that TIDAL cannot resolve (another source) is refused with a
/// message the caller shows, since only TIDAL tracks can join a TIDAL playlist
/// or be fetched here.
export async function resolveTracks(payload: DragPayload): Promise<TrackRow[]> {
  switch (payload.kind) {
    case "tracks":
      return payload.tracks;
    case "track-id": {
      const id = tidalId(payload.id);
      if (id === null) throw new Error(t("picker.notTidalTrack"));
      return [trackRowFromTidal(await api.getTrack(id))];
    }
    case "collection":
      if (payload.target.kind === "album" && tidalId(payload.target.id) === null) {
        return (await api.libraryAlbum(payload.target.id)).tracks;
      }
      return trackRows(await loadTracks(payload.target));
  }
}

/// True when a payload holds only library items, which no TIDAL playlist can
/// take: the drop zone refuses it with the reason. A mixed selection is
/// accepted, and the picker leaves its library rows out and says so.
export function payloadIsLibraryOnly(payload: DragPayload): boolean {
  switch (payload.kind) {
    case "tracks":
      return payload.tracks.length > 0 && payload.tracks.every((row) => tidalId(row.track) === null);
    case "track-id":
      return tidalId(payload.id) === null;
    case "collection":
      return payload.target.kind === "album" && tidalId(payload.target.id) === null;
  }
}
