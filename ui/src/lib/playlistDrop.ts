import type { OxitidePlaylist, Playlist } from "./api";
import type { DropZone } from "./dragDrop.svelte";
import { payloadIsLibraryOnly, payloadSourcePlaylist, resolveTracks } from "./dragPayload";
import type { PlaylistActions } from "./playlists.svelte";
import { t } from "./i18n.svelte";

/// The drop-zone key of a playlist, shared by its tree row and its grid card
/// so both show the same target and pending state.
export function playlistDropKey(uuid: string): string {
  return `pl:${uuid}`;
}

/// An OxiTide playlist as a drop target (V2-D21): it takes tracks of any source
/// and repeats, so only its own rows are refused (dropped back where they came
/// from). Tracks are fetched only on drop; more than one asks first (DD-D15).
export function oxitidePlaylistDropZone(
  playlist: Pick<OxitidePlaylist, "id" | "name">,
  actions: PlaylistActions,
  open: () => void,
): DropZone {
  return {
    key: playlistDropKey(playlist.id),
    accepts(payload) {
      if (payloadSourcePlaylist(payload) === playlist.id) {
        return { ok: false, reason: t("playlist.drop.alreadyHere") };
      }
      return { ok: true, hint: t("playlist.drop.addTo", { playlist: playlist.name }) };
    },
    drop: (payload) =>
      actions.addTracksToOxitide({ id: playlist.id, name: playlist.name }, () => resolveTracks(payload), {
        onOpen: open,
        confirm: true,
        from: payload.kind === "collection" ? payload.target.title || undefined : undefined,
      }),
  };
}

/// A playlist as a drop target (drag-to-playlist spec §4.2): owned playlists
/// take the dragged tracks through `addTracks`; someone else's playlist, or
/// the one the tracks came from, refuses with the reason (DD-D6). Tracks are
/// fetched only on drop (DD-D3); more than one asks first (DD-D15).
export function playlistDropZone(
  playlist: Pick<Playlist, "uuid" | "title" | "owned">,
  actions: PlaylistActions,
  open: () => void,
): DropZone {
  return {
    key: playlistDropKey(playlist.uuid),
    accepts(payload) {
      if (!playlist.owned) return { ok: false, reason: t("playlist.drop.notEditable") };
      if (payloadIsLibraryOnly(payload)) return { ok: false, reason: t("picker.notTidalTrack") };
      if (payloadSourcePlaylist(payload) === playlist.uuid) return { ok: false, reason: t("playlist.drop.alreadyHere") };
      return { ok: true, hint: t("playlist.drop.addTo", { playlist: playlist.title }) };
    },
    drop: (payload) =>
      actions.addTracks(playlist, () => resolveTracks(payload), {
        onOpen: open,
        confirm: true,
        from: payload.kind === "collection" ? payload.target.title || undefined : undefined,
      }),
  };
}
