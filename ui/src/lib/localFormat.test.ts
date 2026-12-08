import { afterEach, describe, expect, it } from "vitest";
import type { AudioFormat, StreamMeta } from "./api";
import {
  factsOf,
  formatSize,
  isLossless,
  localQualityPlate,
  neutralFormatLine,
  rowQualityBadge,
  streamFacts,
} from "./localFormat";
import { setFormatLocale } from "./locale.svelte";
import type { TrackRow } from "./rows";

const flac: AudioFormat = {
  codec: "flac",
  sample_rate: 96_000,
  bit_depth: 24,
  channels: 2,
  bitrate_kbps: 4_608,
};

function row(extra: Partial<TrackRow>): TrackRow {
  return {
    track: "local:one",
    title: "One",
    artist: "Artist",
    duration_secs: 200,
    available: true,
    ...extra,
  };
}

afterEach(() => setFormatLocale("en"));

describe("the neutral format line (V2-D18)", () => {
  it("reads a lossless file as codec, sample rate and bit depth, without its bitrate", () => {
    expect(neutralFormatLine(factsOf(flac))).toBe("FLAC · 96 kHz · 24-bit");
    expect(neutralFormatLine(factsOf({ ...flac, codec: "alac", sample_rate: 44_100, bit_depth: 16 }))).toBe(
      "ALAC · 44.1 kHz · 16-bit",
    );
  });

  it("reads a lossy file as codec and bitrate", () => {
    expect(neutralFormatLine(factsOf({ codec: "aac", sample_rate: 44_100, bit_depth: null, channels: 2, bitrate_kbps: 256 }))).toBe(
      "AAC · 256 kbps",
    );
    expect(neutralFormatLine(factsOf({ codec: "mp3", sample_rate: 44_100, bit_depth: null, channels: 2, bitrate_kbps: null }))).toBe(
      "MP3",
    );
  });

  it("drops a missing part of a lossless line, and names a missing codec", () => {
    expect(neutralFormatLine(factsOf({ ...flac, bit_depth: null }))).toBe("FLAC · 96 kHz");
    expect(neutralFormatLine(factsOf({ ...flac, sample_rate: null }))).toBe("FLAC · 24-bit");
    expect(neutralFormatLine(factsOf({ ...flac, codec: null }))).toBe("Unknown codec · 96 kHz · 24-bit");
    expect(neutralFormatLine(factsOf({ ...flac, codec: "flac", sample_rate: null, bit_depth: null }))).toBe("FLAC");
  });

  it("says the format is unknown when nothing is known", () => {
    expect(neutralFormatLine(null)).toBe("Format unknown");
    expect(neutralFormatLine(factsOf(undefined))).toBe("Format unknown");
    expect(neutralFormatLine(factsOf({ codec: null, sample_rate: null, bit_depth: null, channels: null, bitrate_kbps: null }))).toBe(
      "Format unknown",
    );
  });

  it("reads a stream's zero as unknown", () => {
    const meta: StreamMeta = { quality: null, codec: "flac", sample_rate: 0, bit_depth: 0, channels: 2, bitrate_kbps: null };
    expect(streamFacts(meta)).toEqual({ codec: "flac", sampleRate: null, bitDepth: null, bitrateKbps: null });
    expect(neutralFormatLine(streamFacts(meta))).toBe("FLAC");
    expect(streamFacts(null)).toBeNull();
  });

  it("decides lossless by codec, so a bitrate on a FLAC stream does not make it lossy", () => {
    expect(isLossless(factsOf(flac))).toBe(true);
    expect(isLossless(factsOf({ ...flac, codec: "opus" }))).toBe(false);
    expect(isLossless(factsOf({ ...flac, codec: null }))).toBe(true);
  });

  it("writes the decimal mark and the grouping of the UI's number format", () => {
    setFormatLocale("de");
    expect(neutralFormatLine(factsOf({ ...flac, sample_rate: 44_100, bit_depth: 16 }))).toBe(
      "FLAC · 44,1 kHz · 16-bit",
    );
    expect(neutralFormatLine(factsOf({ codec: "aac", sample_rate: null, bit_depth: null, channels: null, bitrate_kbps: 1_411 }))).toBe(
      "AAC · 1.411 kbps",
    );
  });
});

describe("file sizes", () => {
  it("uses decimal units with the UI number format", () => {
    expect(formatSize(512_000)).toBe("512 kB");
    expect(formatSize(23_400_000)).toBe("23.4 MB");
    expect(formatSize(1_250_000_000)).toBe("1.25 GB");
    setFormatLocale("de");
    expect(formatSize(23_400_000)).toBe("23,4 MB");
  });
});

describe("the player bar's plate for a local stream", () => {
  it("shows the format line in place of the tier", () => {
    const meta: StreamMeta = { quality: null, codec: "flac", sample_rate: 96_000, bit_depth: 24, channels: 2, bitrate_kbps: 4608 };
    expect(localQualityPlate(meta)).toEqual({ tier: "FLAC · 96 kHz · 24-bit", spec: null, max: false });
    expect(localQualityPlate(null).tier).toBe("Format unknown");
  });
});

describe("a track row's quality badge (UP-D3)", () => {
  it("shows a TIDAL row's tier word in compact mode, Lossless and Max in the tier colour", () => {
    expect(rowQualityBadge(row({ track: "tidal:9", quality: "max" }), "compact")).toEqual({
      level: "max",
      word: "MAX",
      rate: null,
      depth: null,
      short: "MAX",
      title: "MAX",
    });
    expect(rowQualityBadge(row({ track: "tidal:9", quality: "lossless" }), "compact")).toMatchObject({
      level: "lossless",
      word: "LOSSLESS",
    });
    expect(rowQualityBadge(row({ track: "tidal:9", quality: "high" }), "compact")).toMatchObject({ level: "lower", word: "AAC" });
  });

  it("shows only the tier's standard numbers in detailed mode until the track has played", () => {
    expect(rowQualityBadge(row({ track: "tidal:9", quality: "lossless" }), "detailed")).toEqual({
      level: "lossless",
      word: null,
      rate: "44.1 kHz",
      depth: "16-bit",
      short: "16/44.1",
      title: "LOSSLESS · 44.1 kHz · 16-bit",
    });
    // Max's rate varies by release: its slot stays empty.
    expect(rowQualityBadge(row({ track: "tidal:9", quality: "max" }), "detailed")).toEqual({
      level: "max",
      word: null,
      rate: null,
      depth: "24-bit",
      short: "24-bit",
      title: "MAX · 24-bit",
    });
    // A tier with no numbers keeps its word.
    expect(rowQualityBadge(row({ track: "tidal:9", quality: "high" }), "detailed")).toMatchObject({ level: "lower", word: "AAC" });
  });

  it("shows the real numbers of a track played at its tier, and the standard ones otherwise", () => {
    const played = { id: "9", tier: "max" as const, codec: "flac", bit_depth: 24, sample_rate: 96_000 };
    expect(rowQualityBadge(row({ track: "tidal:9", quality: "max" }), "detailed", played)).toMatchObject({
      rate: "96 kHz",
      depth: "24-bit",
      short: "24/96",
      title: "MAX · 96 kHz · 24-bit",
    });
    // Played below its best tier (Lossless setting): the stream says nothing about Max.
    const below = { ...played, tier: "lossless" as const, bit_depth: 16, sample_rate: 44_100 };
    expect(rowQualityBadge(row({ track: "tidal:9", quality: "max" }), "detailed", below)).toMatchObject({
      rate: null,
      depth: "24-bit",
    });
  });

  it("always shows a local row's numbers, with its format line as the title", () => {
    for (const mode of ["compact", "detailed"] as const) {
      expect(rowQualityBadge(row({ track: "local:one", format: flac }), mode)).toEqual({
        level: "max",
        word: null,
        rate: "96 kHz",
        depth: "24-bit",
        short: "24/96",
        title: "FLAC · 96 kHz · 24-bit",
      });
    }
    const cd: AudioFormat = { ...flac, sample_rate: 44_100, bit_depth: 16 };
    expect(rowQualityBadge(row({ track: "local:one", format: cd }))).toMatchObject({ level: "lossless", short: "16/44.1" });
    // A lossy file's bitrate sits in the rate slot, muted.
    const mp3: AudioFormat = { codec: "mp3", sample_rate: 44_100, bit_depth: null, channels: 2, bitrate_kbps: 320 };
    expect(rowQualityBadge(row({ track: "local:one", format: mp3 }))).toEqual({
      level: "lower",
      word: null,
      rate: "320 kbps",
      depth: null,
      short: "320 kbps",
      title: "MP3 · 320 kbps",
    });
    expect(rowQualityBadge(row({ track: "local:one", format: { ...mp3, bitrate_kbps: null } }))).toMatchObject({
      level: "lower",
      word: "MP3",
    });
    expect(rowQualityBadge(row({ track: "local:one" }))).toMatchObject({ level: "lower", word: "Format unknown" });
  });

  it("writes the numbers in the UI's number format", () => {
    setFormatLocale("de");
    expect(rowQualityBadge(row({ track: "tidal:9", quality: "lossless" }), "detailed")).toMatchObject({
      rate: "44,1 kHz",
      short: "16/44,1",
    });
  });

  it("gives a streaming row without a tier no badge, whatever it carries", () => {
    expect(rowQualityBadge(row({ track: "tidal:9", format: flac }), "detailed")).toBeNull();
  });
});
