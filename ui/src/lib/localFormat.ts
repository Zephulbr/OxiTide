import type { AudioFormat, KnownFormat, Quality, StreamMeta } from "./api";
import { formatLineWith, isLossless as isLosslessFacts, type FormatFacts } from "./format";
import { t } from "./i18n.svelte";
import { formatLocale } from "./locale.svelte";
import { tierLabel, type QualityDisplay, type QualityPlate, type StreamReadout } from "./quality";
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

/// A track row's quality badge (UP-D3), in two lengths: `full` where the column is wide
/// ("MAX · 96 kHz · 24-bit", "FLAC · 96 kHz · 24-bit") and `short` where it is narrow
/// ("MAX 24/96", "FLAC 24/96"); the table picks one with a container query. `title` is the
/// full text, for the tooltip. `top` draws the source's top tier in the accent.
export interface QualityBadge {
  full: string;
  short: string;
  top: boolean;
  title: string;
}

/// What a tier is known to be without a stream: TIDAL's Lossless is CD quality, its Max
/// tier is 24-bit at a rate that varies by release. AAC tiers say nothing here.
function standardSpec(tier: Quality): FormatFacts | null {
  if (tier === "lossless") return { codec: null, sampleRate: 44_100, bitDepth: 16, bitrateKbps: null };
  if (tier === "max") return { codec: null, sampleRate: null, bitDepth: 24, bitrateKbps: null };
  return null;
}

function rateText(hz: number): string {
  return new Intl.NumberFormat(formatLocale.value, { maximumFractionDigits: 1 }).format(hz / 1000);
}

/// `name` with a spec, in both lengths. A spec with no depth or no rate drops that part.
function withSpec(name: string, spec: FormatFacts | null): { full: string; short: string } {
  const rate = spec?.sampleRate ? rateText(spec.sampleRate) : null;
  const bits = spec?.bitDepth ? String(spec.bitDepth) : null;
  if (rate !== null && bits !== null) {
    return {
      full: t("format.tierSpec", { tier: name, rate, bits }),
      short: t("format.short", { name, bits, rate }),
    };
  }
  if (bits !== null) return { full: t("format.tierDepth", { tier: name, bits }), short: name };
  return { full: name, short: name };
}

/// A local file's line, in both lengths: the neutral line (V2-D18) and its short form.
function localBadge(facts: FormatFacts): { full: string; short: string } {
  const full = neutralFormatLine(facts);
  const name = facts.codec !== null ? facts.codec.toUpperCase() : null;
  if (name === null) return { full, short: full };
  if (isLosslessFacts(facts) && facts.sampleRate !== null && facts.bitDepth !== null) {
    return { full, short: t("format.short", { name, bits: String(facts.bitDepth), rate: rateText(facts.sampleRate) }) };
  }
  if (!isLosslessFacts(facts) && facts.bitrateKbps !== null) {
    return { full, short: t("format.shortLossy", { name, kbps: new Intl.NumberFormat(formatLocale.value).format(facts.bitrateKbps) }) };
  }
  return { full, short: name };
}

/// The badge of a track row. A local row always shows its file's format in full detail. A
/// streaming row (TIDAL) shows its tier; in detailed mode with its spec too: the real format
/// of a track played at that tier (`known`, UP-D4), else the tier's standard spec. A row of
/// any other source, or one whose source said nothing, has no badge.
export function rowQualityBadge(
  row: TrackRow,
  mode: QualityDisplay = "compact",
  known?: KnownFormat,
): QualityBadge | null {
  if (isLocalRef(row.track)) {
    const badge = localBadge(factsOf(row.format));
    return { ...badge, top: false, title: badge.full };
  }
  const tier = row.quality;
  const label = tierLabel(tier);
  if (!tier || label === null) return null;
  const top = tier === "max";
  if (mode === "compact") return { full: label, short: label, top, title: label };
  const spec =
    known && known.tier === tier
      ? { codec: known.codec ?? null, sampleRate: known.sample_rate, bitDepth: known.bit_depth, bitrateKbps: null }
      : standardSpec(tier);
  const badge = withSpec(label, spec);
  return { ...badge, top, title: badge.full };
}
