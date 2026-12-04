import { listen } from "@tauri-apps/api/event";
import { api, type CastInfo, type EngineEvent, type PlaybackState, type Quality, type QueueItem, type RepeatMode, type StreamMeta, type TransitionReport } from "./api";
import { errorMessage } from "./errors";
import { engineError } from "./engineNotices";
import type { Toasts } from "./toasts.svelte";
import { latestPerFrame } from "./latestPerFrame";
import { t } from "./i18n.svelte";
import { announcer } from "./announce.svelte";

export interface PlayerState {
  playing: boolean;
  buffering: boolean;
  current: QueueItem | null;
  current_index: number | null;
  position_ms: number;
  duration_ms: number;
  volume: number;
  /// Exclusive output plays at 100% (the device sets the level); see
  /// `shownVolume`.
  volume_fixed: boolean;
  shuffle: boolean;
  repeat: RepeatMode;
  preferred_quality: Quality;
  output_mode: "shared" | "exclusive";
  bit_perfect: boolean;
  bit_perfect_notice: string | null;
  dsp_active: boolean;
  dsp_stages: string[];
  crossfade_ms: number;
  last_transition?: TransitionReport | null;
  queue: QueueItem[];
  queue_rev: number;
  stream: StreamMeta | null;
  error: string;
  /// Engine error code ("output", "playback", "auth"); drives how the error
  /// clears: output failures wait for the engine to report recovery.
  error_code: string;
  /// The TIDAL Connect device playing the queue; absent while not casting.
  cast?: CastInfo;
}

/// The engine's casting errors (`cast_lost`, `cast_<code>`). The cast's own notices
/// (`cast_changed`) say what happened, so the player neither shows nor retries them.
export function isCastError(code: string): boolean {
  return code.startsWith("cast_");
}

export function emptyState(): PlayerState {
  return {
    playing: false, buffering: false, current: null, current_index: null, position_ms: 0,
    duration_ms: 0, volume: 1, volume_fixed: false, shuffle: false, repeat: "off",
    preferred_quality: "lossless", queue: [], queue_rev: 0, stream: null, error: "",
    error_code: "", output_mode: "shared", bit_perfect: false, bit_perfect_notice: null,
    dsp_active: false, dsp_stages: [], crossfade_ms: 0,
  };
}

/// Apply an engine event to `state` in place. The returned object is the same
/// reference, so Svelte invalidates only the properties that changed: position
/// events arrive every 500 ms and a whole-state replacement re-ran every reader.
export function applyEvent(state: PlayerState, event: EngineEvent): PlayerState {
  switch (event.type) {
    case "state": {
      // `queue` arrives only when its revision moved (Track 13, EF-D1): a
      // volume or pause event must not replace (and re-proxy) a 10k list.
      const { type, queue, cast, ...rest } = event;
      Object.assign(state, rest);
      if (queue !== undefined) state.queue = queue;
      // `cast` is left off the wire while not casting, so absent clears it; an unchanged
      // one keeps its object, as the readers of a long cast expect.
      if (cast?.device_id !== state.cast?.device_id || cast?.device_name !== state.cast?.device_name) {
        state.cast = cast;
      }
      return state;
    }
    case "position":
      state.position_ms = event.position_ms;
      state.duration_ms = event.duration_ms;
      return state;
    case "now_playing":
      state.error = "";
      state.error_code = "";
      return state;
    case "error":
      if (isCastError(event.code)) return state;
      state.error = event.message;
      state.error_code = event.code;
      return state;
    default:
      return state;
  }
}

export function reduce(state: PlayerState, event: EngineEvent): PlayerState {
  return applyEvent({ ...state }, event);
}

/** A seek the slider is pinned to: its target, the position shown when it was asked
 *  for, and when (ms, `Date.now()`). */
export interface PendingSeek {
  target: number;
  from: number;
  at: number;
}

/** A report this close to the target, either side, is the engine there. */
export const SEEK_NEAR_MS = 500;
/** A report up to this far past the target is the engine there too: a cast device
 *  reports about once a second, and its first report after a seek is often 1–2 s on
 *  (T68: the pin held 13:01 for minutes while the device played on). */
export const SEEK_LATE_MS = 3000;
/** However the reports land, the pin goes this long after the seek. */
export const SEEK_HOLD_MS = 4000;

/** Keeps the slider pinned to the requested position until the engine catches up.
 *  A report from before the seek (still in flight when it was asked for) must not
 *  release it, or the slider jumps back: after a forward seek such a report lies before
 *  the target, after a backward one at or past where the seek started (`from`), and
 *  neither counts unless it is within `SEEK_NEAR_MS` of the target, where a jump would
 *  not show. */
export function reconcileSeek(
  pending: PendingSeek | null,
  event: EngineEvent,
  now: number = Date.now(),
): PendingSeek | null {
  if (pending === null) return null;
  if (event.type === "error" || event.type === "now_playing") return null;
  if (now - pending.at >= SEEK_HOLD_MS) return null;
  if (event.type !== "position") return pending;
  const past = event.position_ms - pending.target;
  if (Math.abs(past) <= SEEK_NEAR_MS) return null;
  if (past < 0 || past > SEEK_LATE_MS) return pending;
  const backward = pending.from - pending.target > SEEK_NEAR_MS;
  return backward && event.position_ms >= pending.from ? pending : null;
}

/** Volume to apply when toggling mute: silence when audible, restore when muted. */
export function muteTarget(volume: number, lastVolume: number): number {
  if (volume > 0) return 0;
  return lastVolume > 0 ? lastVolume : 0.5;
}

/** What a volume control shows: 100% while the volume is fixed (exclusive
 *  output leaves the level to the device), else the user's slider. */
export function shownVolume(state: Pick<PlayerState, "volume" | "volume_fixed">): number {
  return state.volume_fixed ? 1 : state.volume;
}

/** Speaker icon for a volume level: crossed when muted, one wave below half, two at/above half. */
export function volumeIcon(volume: number): "volume-x" | "volume-1" | "volume-2" {
  if (volume <= 0) return "volume-x";
  return volume < 0.5 ? "volume-1" : "volume-2";
}

export function createPlayer(toasts?: Toasts) {
  let state = $state<PlayerState>(emptyState());
  // Raw: the pin is replaced whole, and the hold timer compares it by identity.
  let pendingSeek = $state.raw<PendingSeek | null>(null);
  let seekHold: ReturnType<typeof setTimeout> | null = null;
  let lastVolume = 0.5;
  let errorToastId: number | null = null;
  // Drags send at most one volume per frame; a persisting call goes at once
  // and is the only call for its value (a cast device got each level twice).
  const liveVolume = latestPerFrame<number>((v) => void api.setVolume(v, false));
  let persistTimer: ReturnType<typeof setTimeout> | null = null;

  function dismissErrorToast() {
    if (toasts !== undefined && errorToastId !== null) {
      toasts.dismiss(errorToastId);
      errorToastId = null;
    }
  }

  async function init() {
    await listen<EngineEvent>("playback_event", (event) => {
      applyEvent(state, event.payload);
      pendingSeek = reconcileSeek(pendingSeek, event.payload);
      if (event.payload.type === "now_playing") announcer.trackStarted(event.payload.item);
      if (toasts === undefined) return;
      if (event.payload.type === "error") {
        if (isCastError(event.payload.code)) return;
        dismissErrorToast();
        errorToastId = toasts.show(engineError(event.payload.message), {
          severity: "error",
          action: { label: t("common.retry"), run: () => void retry() },
        });
      } else if (event.payload.type === "now_playing") {
        dismissErrorToast();
      } else if (
        event.payload.type === "state" &&
        state.error_code === "output" &&
        state.error !== "" &&
        event.payload.bit_perfect_notice !== state.error
      ) {
        // The engine reopened the output and no longer reports the failure in
        // its notice; clear the error now so the recovered status can show.
        state.error = "";
        state.error_code = "";
        dismissErrorToast();
      }
    });
    try {
      const snapshot = await api.getPlaybackState();
      applyEvent(state, { type: "state", ...snapshot });
      if (snapshot.volume > 0) lastVolume = snapshot.volume;
    } catch {
      /* not logged in yet */
    }
  }

  function seek(ms: number) {
    const target = Math.max(0, Math.round(ms));
    const pin: PendingSeek = { target, from: state.position_ms, at: Date.now() };
    pendingSeek = pin;
    // Let go even when no report comes (a paused device reports no position events).
    if (seekHold !== null) clearTimeout(seekHold);
    seekHold = setTimeout(() => {
      seekHold = null;
      if (pendingSeek === pin) pendingSeek = null;
    }, SEEK_HOLD_MS);
    return api.seek(target);
  }

  async function retry() {
    await api.retry();
    dismissErrorToast();
    // The engine emits a State event, which does not clear the mirrored
    // error; non-output failures clear here once the command was accepted.
    // Output failures stay latched until the engine publishes a state whose
    // notice no longer reports them (the listener above), so the stale bar
    // notice can never flash between the command and the actual recovery.
    if (state.error_code === "output") return;
    state.error = "";
    state.error_code = "";
  }

  /// Rebuild the queue from a saved session: the engine loads the exact order
  /// paused at the saved position, so nothing plays until the user asks.
  async function restore(
    queue: QueueItem[],
    index: number,
    positionMs: number,
    shuffle: boolean,
    repeat: RepeatMode,
    stream: StreamMeta | null = null,
  ) {
    if (queue.length === 0) return;
    await api.restoreSession(queue, index, positionMs, shuffle, repeat);
    const snapshot = await api.getPlaybackState();
    // The engine restores paused without a stream; show the last known stream
    // so the detailed quality readout survives a restart.
    applyEvent(state, { type: "state", ...snapshot, stream: stream ?? snapshot.stream });
  }

  /// `persist` writes the config. A drag sends live values per frame and
  /// persists once on release; `debounce` (wheel ticks) persists once the
  /// steps stop instead of rewriting the config per tick.
  function setVolume(v: number, persist = false, debounce = false) {
    // Fixed: the device sets the level, and the saved slider stays as it is.
    if (state.volume_fixed) return Promise.resolve();
    if (v > 0) lastVolume = v;
    if (persistTimer !== null) clearTimeout(persistTimer);
    persistTimer = null;
    if (persist && !debounce) {
      liveVolume.cancel();
      return api.setVolume(v, true);
    }
    liveVolume.push(v);
    if (persist) {
      persistTimer = setTimeout(() => {
        persistTimer = null;
        void api.setVolume(v, true);
      }, 400);
    }
    return Promise.resolve();
  }

  function toggleMute() {
    return setVolume(muteTarget(state.volume, lastVolume));
  }

  /// Remove one queue row; the toast's Undo puts it back at the same slot.
  async function remove(index: number) {
    const item = state.queue[index];
    await api.queueRemove(index);
    if (item === undefined || toasts === undefined) return;
    const shown = toasts;
    shown.show(t("queue.removed", { title: item.title }), {
      action: {
        label: t("common.undo"),
        run: () =>
          void api
            .queueInsert(index, [item])
            .catch((e) => shown.show(errorMessage(e), { severity: "error" })),
      },
    });
  }

  return {
    get state() { return state; },
    /** The position the slider is pinned to while a seek lands; null otherwise. */
    get pendingSeek() { return pendingSeek?.target ?? null; },
    init,
    playPause: () => api.playPause(),
    retry,
    restore,
    next: () => api.next(),
    prev: () => api.prev(),
    seek,
    setVolume,
    toggleMute,
    setShuffle: (enabled: boolean) => api.setShuffle(enabled),
    setRepeat: (mode: RepeatMode) => api.setRepeat(mode),
    reorder: (from: number, to: number) => api.queueReorder(from, to),
    remove,
    clear: () => api.queueClear(),
  };
}

export type Player = ReturnType<typeof createPlayer>;
