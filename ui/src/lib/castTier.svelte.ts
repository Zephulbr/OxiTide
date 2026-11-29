import { untrack } from "svelte";
import { SvelteMap } from "svelte/reactivity";
import { api, type PlaybackState, type Quality, type Track } from "./api";
import { tidalId, type TrackRef } from "./refs";

/// The tier of the cast quality line, "<device> · <tier>" (spec §5.4). The device fetches
/// its own stream and does not report it, so the tier is worked out here: the track's TIDAL
/// tier, capped by the streaming quality the cast was loaded with. It never carries a
/// sample rate or a bit depth.

export type CastTierLabel = "MAX" | "LOSSLESS" | "AAC";

const TRACK_RANK: Record<string, number> = { LOW: 0, HIGH: 1, LOSSLESS: 2, HI_RES: 3, HI_RES_LOSSLESS: 3 };
const SETTING_RANK: Record<Quality, number> = { low: 0, high: 1, lossless: 2, max: 3 };

/// The best a TIDAL track offers (the HiRes tag outranks the tier name); null when unknown.
export function trackRank(track: Pick<Track, "audioQuality" | "mediaMetadata">): number | null {
  if (track.mediaMetadata?.tags.includes("HIRES_LOSSLESS")) return 3;
  return track.audioQuality ? (TRACK_RANK[track.audioQuality] ?? null) : null;
}

export function cappedTier(rank: number, loaded: Quality): CastTierLabel {
  const best = Math.min(rank, SETTING_RANK[loaded]);
  return best >= 3 ? "MAX" : best === 2 ? "LOSSLESS" : "AAC";
}

type Playing = Pick<PlaybackState, "cast" | "preferred_quality" | "current">;

export function createCastTier(getTrack: (id: number) => Promise<Track> = (id) => api.getTrack(id)) {
  /// The setting when this cast's `state.cast` appeared; a later change is the next cast's.
  let loaded = $state.raw<{ device: string; quality: Quality } | null>(null);
  const ranks = new SvelteMap<TrackRef, number | null>();
  const asked = new Set<TrackRef>();

  async function ask(ref: TrackRef, id: number) {
    asked.add(ref);
    try {
      ranks.set(ref, trackRank(await getTrack(id)));
    } catch {
      // Asked again at the next change of track or cast.
      asked.delete(ref);
    }
  }

  return {
    /// Call from an effect with the player's state (`App.svelte`).
    observe(state: Playing) {
      const device = state.cast?.device_id;
      const quality = state.preferred_quality;
      const ref = state.current?.track_id;
      untrack(() => {
        if (device === undefined) {
          loaded = null;
          return;
        }
        if (loaded?.device !== device) loaded = { device, quality };
        if (ref === undefined || asked.has(ref)) return;
        const id = tidalId(ref);
        if (id !== null) void ask(ref, id);
      });
    },
    /// The current track's tier on the device; null while not casting or not yet known.
    label(state: Playing): CastTierLabel | null {
      if (!state.cast || !state.current) return null;
      const rank = ranks.get(state.current.track_id);
      if (rank === undefined || rank === null) return null;
      return cappedTier(rank, loaded?.quality ?? state.preferred_quality);
    },
    reset() {
      loaded = null;
      ranks.clear();
      asked.clear();
    },
  };
}

export const castTier = createCastTier();
