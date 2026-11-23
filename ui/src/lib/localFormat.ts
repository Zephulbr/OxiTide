import type { AudioFormat, StreamMeta } from "./api";
import { formatLineWith, type FormatFacts } from "./format";
import { t } from "./i18n.svelte";
import { formatLocale } from "./locale.svelte";
import type { QualityPlate, StreamReadout } from "./quality";
import { isLocalRef, type Ref } from "./refs";
import type { TrackRow } from "./rows";

export type { FormatFacts } from "./format";
export { isLossless } from "./format";

/// The desktop's words for a format line (`format.*` in app.json). The shape lives in
/// `lib/format.ts`, shared with the phone remote, which answers the same parts from its own catalog.
const FORMAT_KEYS = {
  unknown: "format.unknown",
  codecUnknown: "format.codecUnknown",
  lossless: "format.lossless",
  losslessRate: "format.losslessRate",
  losslessDepth: "format.losslessDepth",
  lossy: "format.lossy",
} as const;

/// The facts of an index or core format.
export function factsOf(format: AudioFormat | null | undefined): FormatFacts {
  return {
    codec: format?.codec ?? null,
    sampleRate: format?.sample_rate ?? null,
    bitDepth: format?.bit_depth ?? null,
    bitrateKbps: format?.bitrate_kbps ?? null,
  };
}

/// The facts of the stream that plays now. The engine's bitrate is filled for lossless
/// streams too, so the line decides lossless by codec, not by bitrate.
export function streamFacts(meta: StreamMeta | null | undefined): FormatFacts | null {
  if (!meta) return null;
  return {
    codec: meta.codec ?? null,
    sampleRate: meta.sample_rate > 0 ? meta.sample_rate : null,
    bitDepth: meta.bit_depth > 0 ? meta.bit_depth : null,
    bitrateKbps: meta.bitrate_kbps ?? null,
  };
}

/// The neutral format line (V2-D18) in the UI's words and number format.
export function neutralFormatLine(facts: FormatFacts | null): string {
  return formatLineWith(facts, (key, params) => t(FORMAT_KEYS[key], params), formatLocale.value);
}

/// A file size with its unit in the UI language, in decimal units (the units `Intl` names):
/// "512 kB", "23.4 MB", "1.25 GB".
export function formatSize(bytes: number): string {
  const size = Math.max(0, bytes);
  const locale = formatLocale.value;
  const unit = (name: "kilobyte" | "megabyte" | "gigabyte", value: number, digits: number) =>
    new Intl.NumberFormat(locale, {
      style: "unit",
      unit: name,
      unitDisplay: "short",
      maximumFractionDigits: digits,
    }).format(value);
  if (size < 1e6) return unit("kilobyte", size / 1e3, 1);
  if (size < 1e9) return unit("megabyte", size / 1e6, 1);
  return unit("gigabyte", size / 1e9, 2);
}

/// What a surface shows for the playing stream's quality (V2-D18). For a local file (the
/// playing item's ref is `local:`) this is the format line, in place of the TIDAL tier; for a
/// TIDAL stream it is null, and the surface keeps its own TIDAL readout. With no stream yet a
/// local file reads "Format unknown", as `localQualityPlate` does.
export function localStreamLine(
  currentRef: Ref | null | undefined,
  meta: StreamMeta | null | undefined,
): string | null {
  return isLocalRef(currentRef) ? neutralFormatLine(streamFacts(meta)) : null;
}

/// The quality menu's "Now playing" note for a local file: the format line stands for the
/// codec, and it carries the spec too, so there is no second spec. Null before a stream opens.
export function localStreamNote(meta: StreamMeta | null | undefined): StreamReadout | null {
  return meta ? { codec: neutralFormatLine(streamFacts(meta)), spec: null } : null;
}

/// The player bar's plate for a local stream: the format line stands where the TIDAL tier word
/// would be, and there is no second spec. Before a stream opens it reads "Format unknown".
export function localQualityPlate(meta: StreamMeta | null | undefined): QualityPlate {
  return { tier: neutralFormatLine(streamFacts(meta)), spec: null, max: false };
}

/// A track row's quality badge. A TIDAL row keeps its tier. A local row shows the format line,
/// in full, and the same text as its tooltip, since the column is narrow. Other sources have
/// no badge. Only a local row reads `format`, so no TIDAL row takes this path.
export interface QualityBadge {
  label: string;
  top: boolean;
  /// A format line keeps its case and units and truncates in the column; a tier is a
  /// short upper-case word.
  plain: boolean;
  title?: string;
}

export function rowQualityBadge(row: TrackRow): QualityBadge | null {
  if (row.tier) return { label: row.tier.label, top: row.tier.top, plain: false };
  if (!isLocalRef(row.track)) return null;
  const line = neutralFormatLine(factsOf(row.format));
  return { label: line, top: false, plain: true, title: line };
}
