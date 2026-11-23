import type { RemoteState, RemoteStream, RepeatMode } from "../lib/api";
import { formatLineWith, type FormatFacts, type FormatMessage } from "../lib/format";
import { isLocalRef } from "../lib/refs";
import { remoteI18n, t } from "./i18n.svelte";

/// The sleep-timer fade length on the desktop (`SLEEP_FADE_MS`).
export const REMOTE_FADE_MS = 5000;

/// Off → all → one → off, like the desktop transport.
export function nextRepeat(mode: RepeatMode): RepeatMode {
  return mode === "off" ? "all" : mode === "all" ? "one" : "off";
}

/// The phone's words for a format line (`np.format.*`, remote.json). The desktop keeps the same
/// parts under `format.*` in app.json, which the phone never loads.
const PHONE_FORMAT_KEYS = {
  unknown: "np.format.unknown",
  codecUnknown: "np.format.codecUnknown",
  lossless: "np.format.lossless",
  losslessRate: "np.format.losslessRate",
  losslessDepth: "np.format.losslessDepth",
  lossy: "np.format.lossy",
} as const;

const phoneFormat: FormatMessage = (key, params) => t(PHONE_FORMAT_KEYS[key], params);

/// A local stream's badge is its format line, with no detail (V2-D18). It reads the stream's own
/// facts, since a file has no TIDAL tier; with no stream yet there is no badge.
function localBadge(stream: RemoteStream | null): { label: string; detail: string } | null {
  if (!stream) return null;
  const facts: FormatFacts = {
    codec: stream.codec ?? null,
    sampleRate: stream.sampleRate > 0 ? stream.sampleRate : null,
    bitDepth: stream.bitDepth > 0 ? stream.bitDepth : null,
    bitrateKbps: stream.bitrateKbps ?? null,
  };
  return { label: formatLineWith(facts, phoneFormat, remoteI18n.locale), detail: "" };
}

/// Compact badge plus optional detail (`24-bit / 96 kHz`). A local stream (its ref is `local:`)
/// shows its format line instead.
export function qualityBadges(state: RemoteState): { label: string; detail: string } | null {
  const quality = state.current?.audioQuality;
  if (!state.current) return null;
  if (isLocalRef(state.current.trackId)) return localBadge(state.stream);
  const label = quality === "max" ? "MAX" : quality === "lossless" ? "LOSSLESS" : quality ? "AAC" : "";
  const stream = state.stream;
  let detail = "";
  if (stream && stream.sampleRate > 0) {
    const khz = stream.sampleRate / 1000;
    const rate = `${Number.isInteger(khz) ? khz : khz.toFixed(1)} kHz`;
    detail = stream.bitDepth > 0 ? `${stream.bitDepth}-bit / ${rate}` : rate;
  }
  if (!label && !detail) return null;
  return { label, detail };
}

/// Movement (px) before a touch on the cover counts as a volume swipe, so a
/// plain tap never changes the volume.
export const SWIPE_THRESHOLD_PX = 6;
/// Arrow-key / step size for the cover volume control.
export const VOLUME_STEP = 0.05;

/// Volume for a vertical drag on the cover: dragging up by the cover's full
/// height adds 100%. Clamped to 0–1, rounded to whole percent.
export function volumeFromDrag(start: number, deltaY: number, height: number): number {
  const change = height > 0 ? -deltaY / height : 0;
  return Math.round(Math.min(1, Math.max(0, start + change)) * 100) / 100;
}

export function stepVolume(volume: number, direction: 1 | -1): number {
  return Math.round(Math.min(1, Math.max(0, volume + direction * VOLUME_STEP)) * 100) / 100;
}

/// `m:ss` from milliseconds.
export function clock(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  return `${Math.floor(s / 60)}:${(s % 60).toString().padStart(2, "0")}`;
}
