import { SvelteMap } from "svelte/reactivity";
import { api, type OxitidePlaylist, type Playlist } from "./api";
import { tidalId, type PlaylistRef as OxitideRef } from "./refs";
import { rowToQueueItem, type TrackRow } from "./rows";
import { errorMessage } from "./errors";
import { oxitidePlaylists, type OxitidePlaylists } from "./oxitidePlaylists.svelte";
import { invalidatePlaylistCovers } from "./playlistArt.svelte";
import type { Toasts } from "./toasts.svelte";
import { i18n } from "./i18n.svelte";

/// An OxiTide playlist as an add target: its ref and its name.
export interface OxitideTarget {
  id: OxitideRef;
  name: string;
}

export interface PlaylistActions {
  readonly open: boolean;
  readonly step: Step;
  /// True when the picker was opened from a track/album surface (create
  /// navigates to the new playlist); false when opened from Library.
  readonly fromPicker: boolean;
  /// The TIDAL ids of the pending tracks: the ones a TIDAL playlist can take.
  readonly pendingTrackIds: readonly number[];
  /// Every pending track, whatever its source: an OxiTide playlist takes them all.
  readonly pendingRows: readonly TrackRow[];
  /// True when the picker holds the queue to save (the create step's heading).
  readonly savingQueue: boolean;
  /// The name the create step starts with (a mix saved as a playlist); empty when none.
  readonly initialName: string;
  /// Phase-1 skips awaiting a decision (true = "Add both").
  readonly duplicates: readonly PickerTrack[];
  readonly choices: SvelteMap<number, boolean>;
  readonly busy: boolean;
  /// Bumped after a successful create or add so mounted lists (the playlist
  /// tree's counts, the Playlists grid) can refresh.
  readonly revision: number;
  /// The playlist that last received tracks, with a sequence number so an
  /// open Playlist view reloads even when the same playlist gets two adds.
  readonly lastAdded: { uuid: string; seq: number } | null;
  /// The pending add at the confirm step: where it goes, how many distinct
  /// tracks, and the collection they came from (when one was dropped).
  readonly confirming: { playlist: PlaylistRef; count: number; from: string | null } | null;
  /// The playlist an add in progress is going to (confirm and duplicates steps).
  readonly target: PlaylistRef | null;
  openPicker(tracks: readonly TrackRow[]): void;
  /// Adds the pending tracks to an OxiTide playlist (any track can join one) and closes.
  addToOxitide(playlist: OxitideTarget): Promise<void>;
  /// Like `addTracks`, for an OxiTide playlist: a drop on its sidebar row. Duplicates
  /// are allowed (the playlist keeps repeats), so only the confirm step can stop it.
  addTracksToOxitide(
    playlist: OxitideTarget,
    tracks: TrackRow[] | (() => Promise<TrackRow[]>),
    options?: AddOptions,
  ): Promise<void>;
  /// Opens the picker on the create step for a new OxiTide playlist. With `tracks`
  /// they become its first entries; `saveQueue` titles the step "Save queue as playlist";
  /// `name` is the name the field starts with (the user can edit it).
  openCreateOxitide(tracks?: readonly TrackRow[], options?: { saveQueue?: boolean; name?: string }): void;
  /// Creates an OxiTide playlist from the form, with the pending tracks as its entries.
  createOxitide(name: string, description: string): Promise<OxitidePlaylist | null>;
  /// Add straight to `playlist` without the list step (a drag dropped on
  /// it). `tracks` may be a loader (a dropped album), whose failure is
  /// reported like the add's. With `confirm`, more than one track stops at
  /// the confirm step first (`from` names the dropped collection there).
  /// Phase 1 skips duplicates; anything skipped opens the picker at its
  /// duplicates step. `onOpen` puts an Open action on the success toast.
  addTracks(
    playlist: PlaylistRef,
    tracks: TrackRow[] | (() => Promise<TrackRow[]>),
    options?: AddOptions,
  ): Promise<void>;
  /// Runs the add waiting at the confirm step.
  confirmAdd(): Promise<void>;
  openCreate(): void;
  startCreate(): void;
  close(): void;
  reset(): void;
  addTo(playlist: Playlist): Promise<void>;
  createAndAdd(name: string, description: string, isPublic: boolean): Promise<Playlist | null>;
  setChoice(trackId: number, addBoth: boolean): void;
  setAllChoices(addBoth: boolean): void;
  confirmDuplicates(): Promise<void>;
}

type Step = "list" | "create" | "create-oxitide" | "confirm" | "duplicates";

/// The parts of a playlist an add needs.
export type PlaylistRef = Pick<Playlist, "uuid" | "title">;

export interface AddOptions {
  onOpen?: () => void;
  /// Ask before adding more than one track (a drop that may have missed).
  confirm?: boolean;
  /// The dropped collection's name, for the confirm step.
  from?: string;
}

function dedupe(ids: number[]): number[] {
  return [...new Set(ids)];
}

/// A track waiting in the picker: its TIDAL id, which the playlist API takes,
/// and its row, which the picker shows.
export interface PickerTrack {
  id: number;
  row: TrackRow;
}

/// The rows a TIDAL playlist can take, and how many were left out: another
/// source's track has no TIDAL id and belongs to no TIDAL playlist, so the caller
/// says so rather than dropping it silently. An OxiTide playlist takes them all.
function pickerTracks(rows: readonly TrackRow[]): { picks: PickerTrack[]; skipped: number } {
  const picks: PickerTrack[] = [];
  let skipped = 0;
  for (const row of rows) {
    const id = tidalId(row.track);
    if (id !== null) picks.push({ id, row });
    else skipped += 1;
  }
  return { picks, skipped };
}

/// The add-to-playlist picker and playlist creation flow. Track edits
/// (remove/move) are direct API calls in the views; creation, the two-phase
/// duplicate flow, and reset-on-logout live here. Outcomes surface as toasts.
/// OxiTide playlists (V2-D21) take any track and repeats, so they skip the
/// duplicates step; TIDAL's keep it.
export function createPlaylistActions(
  toasts: Toasts,
  oxitide: OxitidePlaylists = oxitidePlaylists,
): PlaylistActions {
  let open = $state(false);
  let step = $state<Step>("list");
  let fromPicker = $state(false);
  let tracks = $state<PickerTrack[]>([]);
  let rows = $state.raw<TrackRow[]>([]);
  let savingQueue = $state(false);
  let initialName = $state("");
  /// Where the add at the confirm and duplicates steps is going.
  let targetKind = $state<"tidal" | "oxitide">("tidal");
  let duplicates = $state<PickerTrack[]>([]);
  const choices = new SvelteMap<number, boolean>();
  let busy = $state(false);
  let revision = $state(0);
  let lastAdded = $state<{ uuid: string; seq: number } | null>(null);
  let addSeq = 0;
  let target = $state<PlaylistRef | null>(null);
  // The confirm step's collection name and the success toast's Open action.
  let confirmFrom = $state<string | null>(null);
  let onOpenAfter: (() => void) | undefined;

  function clearState() {
    step = "list";
    fromPicker = false;
    tracks = [];
    rows = [];
    savingQueue = false;
    initialName = "";
    targetKind = "tidal";
    duplicates = [];
    choices.clear();
    target = null;
    confirmFrom = null;
    onOpenAfter = undefined;
  }

  function openPicker(next: readonly TrackRow[]) {
    if (next.length === 0) return;
    clearState();
    fromPicker = true;
    rows = [...next];
    // The picker's TIDAL section offers only these; it says when it left some out.
    tracks = pickerTracks(next).picks;
    open = true;
  }

  function openCreateOxitide(
    next: readonly TrackRow[] = [],
    options: { saveQueue?: boolean; name?: string } = {},
  ) {
    clearState();
    fromPicker = next.length > 0;
    rows = [...next];
    savingQueue = options.saveQueue === true;
    initialName = options.name ?? "";
    step = "create-oxitide";
    open = true;
  }

  function openCreate() {
    clearState();
    step = "create";
    open = true;
  }

  function startCreate() {
    step = "create";
  }

  function close() {
    open = false;
    clearState();
  }

  /// Mounted lists refresh their counts; an open view of the playlist reloads.
  function noteAdded(uuid: string) {
    invalidatePlaylistCovers(uuid);
    revision += 1;
    lastAdded = { uuid, seq: ++addSeq };
  }

  /// Phase 1 of an add of `tracks`: duplicates are skipped. Returns how many
  /// were requested when all landed; otherwise null, with the skipped tracks
  /// waiting at the duplicates step for `playlist`.
  async function addSkippingDuplicates(playlist: PlaylistRef): Promise<number | null> {
    target = playlist;
    const requested = dedupe(tracks.map((t) => t.id));
    const added = new Set(await api.addPlaylistTracks(playlist.uuid, requested, false));
    if (added.size > 0) noteAdded(playlist.uuid);
    else invalidatePlaylistCovers(playlist.uuid);
    const skipped = requested.filter((id) => !added.has(id));
    if (skipped.length === 0) return requested.length;
    const skippedSet = new Set(skipped);
    const seen = new Set<number>();
    duplicates = tracks.filter((t) => {
      if (!skippedSet.has(t.id) || seen.has(t.id)) return false;
      seen.add(t.id);
      return true;
    });
    for (const t of duplicates) choices.set(t.id, false);
    step = "duplicates";
    return null;
  }

  async function addTo(playlist: Playlist) {
    if (busy) return;
    busy = true;
    try {
      const count = await addSkippingDuplicates(playlist);
      if (count !== null) {
        toasts.show(i18n.t("playlist.addedCount", { count, playlist: playlist.title }), { severity: "success" });
        close();
      }
    } catch (e) {
      toasts.show(errorMessage(e), { severity: "error" });
    } finally {
      busy = false;
    }
  }

  /// Adds the pending `tracks` to `playlist` and reports it: a success toast
  /// (with Open), or the duplicates step left open for what was skipped.
  async function addPending(playlist: PlaylistRef) {
    try {
      const count = await addSkippingDuplicates(playlist);
      if (count === null) {
        open = true;
        return;
      }
      const message =
        count === 1
          ? i18n.t("playlist.addedOne", { title: tracks[0].row.title, playlist: playlist.title })
          : i18n.t("playlist.addedMany", { count, playlist: playlist.title });
      const onOpen = onOpenAfter;
      toasts.show(message, {
        severity: "success",
        action: onOpen ? { label: i18n.t("menu.open"), run: onOpen } : undefined,
      });
      close();
    } catch (e) {
      toasts.show(errorMessage(e), { severity: "error" });
      close();
    }
  }

  async function addTracks(
    playlist: PlaylistRef,
    source: TrackRow[] | (() => Promise<TrackRow[]>),
    options: AddOptions = {},
  ) {
    if (open) return;
    if (busy) {
      toasts.show(i18n.t("playlist.stillAdding"), { severity: "info" });
      return;
    }
    busy = true;
    clearState();
    try {
      const { picks: next, skipped } = pickerTracks(typeof source === "function" ? await source() : source);
      if (skipped > 0) toasts.show(i18n.t("picker.notTidalTrack"), { severity: "info" });
      if (next.length === 0) return;
      tracks = next;
      onOpenAfter = options.onOpen;
      if (options.confirm && dedupe(next.map((t) => t.id)).length > 1) {
        target = playlist;
        confirmFrom = options.from ?? null;
        step = "confirm";
        open = true;
        return;
      }
      await addPending(playlist);
    } catch (e) {
      toasts.show(errorMessage(e), { severity: "error" });
      clearState();
    } finally {
      busy = false;
    }
  }

  /// Adds the pending `rows` to an OxiTide playlist, one entry per row (repeats stay),
  /// and reports it. The backend's change event refreshes the list and any open page.
  async function addPendingOxitide(playlist: OxitideTarget) {
    const items = rows.map(rowToQueueItem);
    try {
      oxitide.apply(await api.oxitidePlaylistAdd(playlist.id, items));
      const message =
        items.length === 1
          ? i18n.t("playlist.addedOne", { title: items[0].title, playlist: playlist.name })
          : i18n.t("playlist.addedMany", { count: items.length, playlist: playlist.name });
      const onOpen = onOpenAfter;
      toasts.show(message, {
        severity: "success",
        action: onOpen ? { label: i18n.t("menu.open"), run: onOpen } : undefined,
      });
    } catch (e) {
      toasts.show(errorMessage(e), { severity: "error" });
    }
    close();
  }

  async function addToOxitide(playlist: OxitideTarget) {
    if (busy || rows.length === 0) return;
    busy = true;
    try {
      await addPendingOxitide(playlist);
    } finally {
      busy = false;
    }
  }

  async function addTracksToOxitide(
    playlist: OxitideTarget,
    source: TrackRow[] | (() => Promise<TrackRow[]>),
    options: AddOptions = {},
  ) {
    if (open) return;
    if (busy) {
      toasts.show(i18n.t("playlist.stillAdding"), { severity: "info" });
      return;
    }
    busy = true;
    clearState();
    try {
      const next = typeof source === "function" ? await source() : source;
      if (next.length === 0) return;
      rows = [...next];
      onOpenAfter = options.onOpen;
      if (options.confirm && next.length > 1) {
        target = { uuid: playlist.id, title: playlist.name };
        targetKind = "oxitide";
        confirmFrom = options.from ?? null;
        step = "confirm";
        open = true;
        return;
      }
      await addPendingOxitide(playlist);
    } catch (e) {
      toasts.show(errorMessage(e), { severity: "error" });
      clearState();
    } finally {
      busy = false;
    }
  }

  async function createOxitide(name: string, description: string): Promise<OxitidePlaylist | null> {
    if (busy) return null;
    busy = true;
    try {
      const items = rows.map(rowToQueueItem);
      const made = await oxitide.create(name, description, items);
      toasts.show(
        items.length > 0
          ? i18n.t("oxitide.createdWith", { playlist: made.name, count: items.length })
          : i18n.t("oxitide.created", { playlist: made.name }),
        { severity: "success" },
      );
      close();
      return made;
    } catch (e) {
      toasts.show(errorMessage(e), { severity: "error" });
      return null;
    } finally {
      busy = false;
    }
  }

  async function confirmAdd() {
    if (busy || step !== "confirm" || !target) return;
    busy = true;
    try {
      // For an OxiTide target the confirm step's `uuid` is the playlist's full ref.
      if (targetKind === "oxitide") await addPendingOxitide({ id: target.uuid as OxitideRef, name: target.title });
      else await addPending(target);
    } finally {
      busy = false;
    }
  }

  async function confirmDuplicates() {
    if (busy || !target) return;
    const addBoth = dedupe(
      duplicates.filter((t) => choices.get(t.id) === true).map((t) => t.id),
    );
    const uniqueDuplicates = dedupe(duplicates.map((t) => t.id));
    busy = true;
    try {
      if (addBoth.length > 0) {
        await api.addPlaylistTracks(target.uuid, addBoth, true);
        noteAdded(target.uuid);
      }
      const kept = uniqueDuplicates.length - addBoth.length;
      const message =
        addBoth.length === 0
          ? i18n.t("playlist.keptDuplicates", { kept })
          : kept === 0
            ? i18n.t("playlist.addedCopies", { count: addBoth.length })
            : i18n.t("playlist.addedCopiesKept", { count: addBoth.length, kept });
      toasts.show(message, { severity: "info" });
      close();
    } catch (e) {
      toasts.show(i18n.t("playlist.duplicatesFailed", { error: errorMessage(e) }), {
        severity: "error",
      });
    } finally {
      busy = false;
    }
  }

  async function createAndAdd(
    name: string,
    description: string,
    isPublic: boolean,
  ): Promise<Playlist | null> {
    if (busy) return null;
    busy = true;
    try {
      const created = await api.createPlaylist(name, description);
      revision += 1;
      if (isPublic) {
        try {
          await api.setPlaylistPublic(created.uuid, true);
        } catch (e) {
          toasts.show(
            i18n.t("playlist.createdNotPublic", { playlist: created.title, error: errorMessage(e) }),
            { severity: "error" },
          );
        }
      }
      const ids = dedupe(tracks.map((t) => t.id));
      if (ids.length > 0) {
        try {
          await api.addPlaylistTracks(created.uuid, ids, false);
          invalidatePlaylistCovers(created.uuid);
          toasts.show(i18n.t("playlist.createdWith", { playlist: created.title, count: ids.length }), {
            severity: "success",
          });
        } catch (e) {
          toasts.show(
            i18n.t("playlist.createdAddFailed", { playlist: created.title, count: ids.length, error: errorMessage(e) }),
            { severity: "error" },
          );
        }
      } else {
        toasts.show(i18n.t("playlist.created", { playlist: created.title }), { severity: "success" });
      }
      close();
      return created;
    } catch (e) {
      toasts.show(errorMessage(e), { severity: "error" });
      return null;
    } finally {
      busy = false;
    }
  }

  return {
    get open() {
      return open;
    },
    get step() {
      return step;
    },
    get fromPicker() {
      return fromPicker;
    },
    get pendingTrackIds() {
      return tracks.map((t) => t.id);
    },
    get pendingRows() {
      return rows;
    },
    get initialName() {
      return initialName;
    },
    get savingQueue() {
      return savingQueue;
    },
    get duplicates() {
      return duplicates;
    },
    get choices() {
      return choices;
    },
    get busy() {
      return busy;
    },
    get revision() {
      return revision;
    },
    get lastAdded() {
      return lastAdded;
    },
    get target() {
      return target;
    },
    get confirming() {
      if (step !== "confirm" || !target) return null;
      const count = targetKind === "oxitide" ? rows.length : dedupe(tracks.map((t) => t.id)).length;
      return { playlist: target, count, from: confirmFrom };
    },
    openPicker,
    addToOxitide,
    addTracksToOxitide,
    openCreateOxitide,
    createOxitide,
    addTracks,
    confirmAdd,
    openCreate,
    startCreate,
    close,
    reset: close,
    addTo,
    createAndAdd,
    setChoice: (trackId, addBoth) => {
      choices.set(trackId, addBoth);
    },
    setAllChoices: (addBoth) => {
      for (const t of duplicates) choices.set(t.id, addBoth);
    },
    confirmDuplicates,
  };
}
