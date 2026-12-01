import { untrack } from "svelte";
import type { PlaybackState } from "./api";
import { t } from "./i18n.svelte";

/// The player's "waiting" line, and what it says while casting (T68). The engine reports
/// `buffering` for a cast from the load until the device reports PLAYING (the bench
/// receiver sits PAUSED until the controller's 3 s play fallback), and again whenever the
/// device itself reports BUFFERING. The wire does not tell the two apart, so this store
/// remembers the device and track the device has been heard playing: until then the line
/// is "Starting on <device>…", after it "Buffering on <device>…" (a seek, a stall). On the
/// PC the line stays the stream's own "waiting for network…".

type Watched = Pick<PlaybackState, "cast" | "current" | "playing" | "buffering">;

function keyOf(state: Pick<PlaybackState, "cast" | "current">): string | null {
  if (!state.cast || !state.current) return null;
  return `${state.cast.device_id}\n${state.current.track_id}`;
}

export function createCastStart() {
  /// The device and track last heard playing (not buffering) while casting.
  let started = $state<string | null>(null);

  return {
    /// Call from an effect with the player's state (`App.svelte`).
    observe(state: Watched) {
      const key = keyOf(state);
      const heard = state.playing && !state.buffering;
      untrack(() => {
        if (key === null) started = null;
        else if (heard && started !== key) started = key;
      });
    },
    /// The waiting line; null while nothing waits.
    line(state: Watched): string | null {
      if (!state.buffering) return null;
      const device = state.cast?.device_name;
      if (device === undefined) return t("player.waitingForNetwork");
      const key = keyOf(state);
      return t(key !== null && started === key ? "cast.strip.buffering" : "cast.strip.starting", { device });
    },
    reset() {
      started = null;
    },
  };
}

export const castStart = createCastStart();
