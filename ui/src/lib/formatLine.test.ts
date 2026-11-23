import { describe, expect, it } from "vitest";
import { formatLineWith, isLossless, type FormatFacts, type FormatKey } from "./format";

/// The English parts, so these tests check the shape that the desktop and the phone share.
function english(key: FormatKey, params: Record<string, string> = {}): string {
  switch (key) {
    case "unknown":
      return "Format unknown";
    case "codecUnknown":
      return "Unknown codec";
    case "lossless":
      return `${params.codec} · ${params.rate} kHz · ${params.bits}-bit`;
    case "losslessRate":
      return `${params.codec} · ${params.rate} kHz`;
    case "losslessDepth":
      return `${params.codec} · ${params.bits}-bit`;
    case "lossy":
      return `${params.codec} · ${params.kbps} kbps`;
  }
}

const flac: FormatFacts = { codec: "flac", sampleRate: 96_000, bitDepth: 24, bitrateKbps: 4_608 };
const line = (facts: FormatFacts | null, locale = "en") => formatLineWith(facts, english, locale);

describe("the shared format line (V2-D18)", () => {
  it("reads a lossless file as codec, sample rate and bit depth, without its bitrate", () => {
    expect(line(flac)).toBe("FLAC · 96 kHz · 24-bit");
    expect(line({ codec: "alac", sampleRate: 44_100, bitDepth: 16, bitrateKbps: null })).toBe("ALAC · 44.1 kHz · 16-bit");
  });

  it("reads a lossy file as codec and bitrate", () => {
    expect(line({ codec: "aac", sampleRate: 44_100, bitDepth: null, bitrateKbps: 256 })).toBe("AAC · 256 kbps");
    expect(line({ codec: "mp3", sampleRate: 44_100, bitDepth: null, bitrateKbps: null })).toBe("MP3");
  });

  it("drops a missing part, and names a missing codec", () => {
    expect(line({ ...flac, bitDepth: null })).toBe("FLAC · 96 kHz");
    expect(line({ ...flac, sampleRate: null })).toBe("FLAC · 24-bit");
    expect(line({ ...flac, codec: null })).toBe("Unknown codec · 96 kHz · 24-bit");
  });

  it("says the format is unknown when nothing is known", () => {
    expect(line(null)).toBe("Format unknown");
    expect(line({ codec: null, sampleRate: null, bitDepth: null, bitrateKbps: null })).toBe("Format unknown");
  });

  it("writes the decimal mark and grouping of the locale it is given", () => {
    expect(line({ ...flac, sampleRate: 44_100, bitDepth: 16 }, "de")).toBe("FLAC · 44,1 kHz · 16-bit");
    expect(line({ codec: "aac", sampleRate: null, bitDepth: null, bitrateKbps: 1_411 }, "de")).toBe("AAC · 1.411 kbps");
  });
});

describe("isLossless", () => {
  it("decides by codec, so a bitrate on a FLAC stream does not make it lossy", () => {
    expect(isLossless(flac)).toBe(true);
    expect(isLossless({ ...flac, codec: "opus" })).toBe(false);
    expect(isLossless({ ...flac, codec: null })).toBe(true);
    expect(isLossless({ codec: null, sampleRate: null, bitDepth: null, bitrateKbps: 256 })).toBe(false);
  });
});
