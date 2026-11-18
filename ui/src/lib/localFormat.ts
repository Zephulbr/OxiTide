import type { AudioFormat, StreamMeta } from "./api";
import { t } from "./i18n.svelte";
import { LOCAL_SOURCE } from "./localLibrary";
import { formatLocale } from "./locale.svelte";
import { refSource } from "./refs";
import type { TrackRow } from "./rows";
import type { QualityPlate } from "./quality";

/// What a file's format line is made of, with unknown as `null` (V2-D18). `AudioFormat`
/// (core, the index, a track row) says `null` for unknown; `StreamMeta` (the engine's stream)
/// says `0`, so each is read into this one shape.
export interface FormatFacts {
  codec: string | null;
  /** Hz. */
  sampleRate: number | null;
  bitDepth: number | null;
  bitrateKbps: number | null;
}

/// Codecs whose audio is the decoded samples, in the names the index stores them under
/// (`tags` reads `flac`, `alac`, `pcm`, and the rest of the lossless set).
const LOSSLESS_CODECS = new Set(["flac", "alac", "pcm", "wav", "aiff", "ape", "wavpack", "dsd"]);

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

/// Lossless by codec. With no codec at all, a known rate or depth means lossless.
export function isLossless(facts: FormatFacts): boolean {
  if (facts.codec !== null) return LOSSLESS_CODECS.has(facts.codec.toLowerCase());
  return facts.sampleRate !== null || facts.bitDepth !== null;
}

function kiloHertz(hz: number): string {
  return new Intl.NumberFormat(formatLocale.value, { maximumFractionDigits: 1 }).format(hz / 1000);
}

function count(value: number): string {
  return new Intl.NumberFormat(formatLocale.value).format(value);
}

/// The neutral format line (V2-D18): `FLAC · 96 kHz · 24-bit` for lossless and `AAC · 256 kbps`
/// for lossy. Each shape is one whole message; a missing part drops out of its shape, and a
/// missing codec reads "Unknown codec". Nothing known reads "Format unknown".
export function neutralFormatLine(facts: FormatFacts | null): string {
  if (
    facts === null ||
    (facts.codec === null && facts.sampleRate === null && facts.bitDepth === null && facts.bitrateKbps === null)
  ) {
    return t("format.unknown");
  }
  const name = facts.codec !== null ? facts.codec.toUpperCase() : t("format.codecUnknown");
  if (isLossless(facts)) {
    const rate = facts.sampleRate !== null ? kiloHertz(facts.sampleRate) : null;
    const bits = facts.bitDepth !== null ? String(facts.bitDepth) : null;
    if (rate !== null && bits !== null) return t("format.lossless", { codec: name, rate, bits });
    if (rate !== null) return t("format.losslessRate", { codec: name, rate });
    if (bits !== null) return t("format.losslessDepth", { codec: name, bits });
    return name;
  }
  if (facts.bitrateKbps !== null) return t("format.lossy", { codec: name, kbps: count(facts.bitrateKbps) });
  return name;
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

/// The player bar's plate for a local stream: the format line stands where the TIDAL tier
/// word would be, and there is no second spec. Before a stream opens it reads "Format unknown".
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
  if (refSource(row.track) !== LOCAL_SOURCE) return null;
  const line = neutralFormatLine(factsOf(row.format));
  return { label: line, top: false, plain: true, title: line };
}
