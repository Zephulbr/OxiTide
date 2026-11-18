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

describe("a track row's quality badge", () => {
  it("keeps a TIDAL row's tier", () => {
    expect(rowQualityBadge(row({ track: "tidal:9", tier: { label: "MAX", top: true } }))).toEqual({
      label: "MAX",
      top: true,
      plain: false,
    });
  });

  it("shows a local row's format line, with the same text as its title", () => {
    expect(rowQualityBadge(row({ track: "local:one", format: flac }))).toEqual({
      label: "FLAC · 96 kHz · 24-bit",
      top: false,
      plain: true,
      title: "FLAC · 96 kHz · 24-bit",
    });
    expect(rowQualityBadge(row({ track: "local:one" }))).toEqual({
      label: "Format unknown",
      top: false,
      plain: true,
      title: "Format unknown",
    });
  });

  it("gives a TIDAL row without a tier no badge, whatever it carries", () => {
    expect(rowQualityBadge(row({ track: "tidal:9", format: flac }))).toBeNull();
  });
});
