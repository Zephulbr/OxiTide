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

/// How a row's quality is drawn (UP-D3): `max` and `lossless` take the tier colour (a Max
/// tier word is outlined as well), `lower` (lossy, or unknown) stays muted.
export type QualityLevel = "max" | "lossless" | "lower";

/// A track row's quality badge (UP-D3). Where the column is wide it is either a `word`
/// (a compact TIDAL row's tier, a tier with no numbers such as AAC, "Format unknown") or the
/// numbers alone in two aligned slots: `rate` ("96 kHz", or a lossy file's "320 kbps") and
/// `depth` ("24-bit"), either of which may be empty. Where it is narrow it is `short`
/// ("24/96", "320 kbps", the word); the table picks one with a container query. `title` is the
/// whole line with its tier or codec, for the tooltip.
export interface QualityBadge {
  level: QualityLevel;
  word: string | null;
  rate: string | null;
  depth: string | null;
  short: string;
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

/// A badge of numbers: the rate and depth slots, and the short form ("24/96"; one part alone
/// in its slot's words). Null when neither is known.
function numbers(
  level: QualityLevel,
  rate: string | null,
  bits: string | null,
  title: string,
): QualityBadge | null {
  const rateSlot = rate !== null ? t("format.rate", { rate }) : null;
  const depthSlot = bits !== null ? t("format.depth", { bits }) : null;
  if (rateSlot === null && depthSlot === null) return null;
  const short = rate !== null && bits !== null ? t("format.spec", { bits, rate }) : (rateSlot ?? depthSlot ?? "");
  return { level, word: null, rate: rateSlot, depth: depthSlot, short, title };
}

function wordBadge(level: QualityLevel, word: string, title = word): QualityBadge {
  return { level, word, rate: null, depth: null, short: word, title };
}

/// Hi-res: past CD quality in depth or in rate (TIDAL's Max is 24-bit at any rate).
function isHiRes(facts: FormatFacts): boolean {
  return (facts.bitDepth ?? 0) > 16 || (facts.sampleRate ?? 0) > 48_000;
}

/// A local file's badge: its numbers (a lossy file's bitrate in the rate slot), the neutral
/// line (V2-D18) as its title. With no numbers, the codec, or "Format unknown".
function localBadge(facts: FormatFacts): QualityBadge {
  const title = neutralFormatLine(facts);
  if (isLosslessFacts(facts)) {
    const level = isHiRes(facts) ? "max" : "lossless";
    const rate = facts.sampleRate !== null ? rateText(facts.sampleRate) : null;
    const bits = facts.bitDepth !== null ? String(facts.bitDepth) : null;
    return numbers(level, rate, bits, title) ?? wordBadge(level, facts.codec?.toUpperCase() ?? title, title);
  }
  if (facts.bitrateKbps !== null) {
    const kbps = t("format.kbps", { kbps: new Intl.NumberFormat(formatLocale.value).format(facts.bitrateKbps) });
    return { level: "lower", word: null, rate: kbps, depth: null, short: kbps, title };
  }
  return wordBadge("lower", facts.codec?.toUpperCase() ?? title, title);
}

/// The badge of a track row. A local row always shows its file's numbers. A streaming row
/// (TIDAL) shows its tier word in compact mode; in detailed mode the numbers alone: the real
/// format of a track played at that tier (`known`, UP-D4), else the tier's standard spec, with
/// the tier word kept for its title. A tier with no numbers (AAC) keeps its word. A row of any
/// other source, or one whose source said nothing, has no badge.
export function rowQualityBadge(
  row: TrackRow,
  mode: QualityDisplay = "compact",
  known?: KnownFormat,
): QualityBadge | null {
  if (isLocalRef(row.track)) return localBadge(factsOf(row.format));
  const tier = row.quality;
  const label = tierLabel(tier);
  if (!tier || label === null) return null;
  const level: QualityLevel = tier === "max" ? "max" : tier === "lossless" ? "lossless" : "lower";
  if (mode === "compact") return wordBadge(level, label);
  const spec =
    known && known.tier === tier
      ? { codec: known.codec ?? null, sampleRate: known.sample_rate, bitDepth: known.bit_depth, bitrateKbps: null }
      : standardSpec(tier);
  const rate = spec?.sampleRate ? rateText(spec.sampleRate) : null;
  const bits = spec?.bitDepth ? String(spec.bitDepth) : null;
  const title =
    rate !== null && bits !== null
      ? t("format.tierSpec", { tier: label, rate, bits })
      : bits !== null
        ? t("format.tierDepth", { tier: label, bits })
        : label;
  return numbers(level, rate, bits, title) ?? wordBadge(level, label);
}
