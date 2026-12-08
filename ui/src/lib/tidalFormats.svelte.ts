import { api, type KnownFormat, type Quality, type StreamMeta } from "./api";
import { isRef, refId, refSource, type Ref } from "./refs";
import type { QualityDisplay } from "./quality";

/// The real formats of the TIDAL tracks played here (UP-D4): track id → its
/// format. Loaded once; a track that plays adds itself while it plays, so its
/// rows show the real format without a reload (the backend records the same).
let known = $state.raw<ReadonlyMap<string, KnownFormat>>(new Map());
let loading: Promise<void> | null = null;

/// The quality display setting (compact or detailed), shared with the track
/// lists. App keeps it in step with `[ui] quality_display`.
let mode = $state<QualityDisplay>("compact");

export const qualityDisplay = {
  get mode(): QualityDisplay {
    return mode;
  },
  set mode(value: QualityDisplay) {
    mode = value;
  },
};

export const tidalFormats = {
  /// The known format of a TIDAL track ref; undefined for any other ref or an
  /// unknown track.
  of(ref: Ref | null | undefined): KnownFormat | undefined {
    if (!ref || !isRef(ref) || refSource(ref) !== "tidal") return undefined;
    return known.get(refId(ref));
  },
  /// The backend's record, once per session.
  load(): Promise<void> {
    loading ??= api
      .tidalKnownFormats()
      .then((list) => {
        const next = new Map(known);
        for (const format of list) if (!next.has(format.id)) next.set(format.id, format);
        known = next;
      })
      .catch(() => {
        loading = null;
      });
    return loading;
  },
  /// The track playing now and its stream: a TIDAL stream with a tier and a known
  /// rate and depth is learned at once.
  learn(ref: Ref | null | undefined, stream: StreamMeta | null | undefined): void {
    if (!ref || !stream || !isRef(ref) || refSource(ref) !== "tidal") return;
    const tier: Quality | null | undefined = stream.quality;
    if (!tier || stream.bit_depth <= 0 || stream.sample_rate <= 0) return;
    const id = refId(ref);
    const old = known.get(id);
    if (
      old &&
      old.tier === tier &&
      old.bit_depth === stream.bit_depth &&
      old.sample_rate === stream.sample_rate &&
      (old.codec ?? null) === (stream.codec ?? null)
    ) {
      return;
    }
    const next = new Map(known);
    next.set(id, { id, tier, codec: stream.codec ?? null, bit_depth: stream.bit_depth, sample_rate: stream.sample_rate });
    known = next;
  },
  /// Tests: forget everything.
  reset(): void {
    known = new Map();
    loading = null;
  },
};
