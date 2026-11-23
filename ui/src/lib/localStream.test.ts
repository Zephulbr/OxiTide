import { afterEach, describe, expect, it } from "vitest";
import type { StreamMeta } from "./api";
import { localQualityPlate, localStreamLine, localStreamNote } from "./localFormat";
import { setFormatLocale } from "./locale.svelte";
import { formatQuality } from "./quality";
import { isLocalRef } from "./refs";

const local: StreamMeta = {
  quality: null,
  codec: "flac",
  sample_rate: 96_000,
  bit_depth: 24,
  channels: 2,
  bitrate_kbps: 4_608,
};
const tidal: StreamMeta = { ...local, quality: "max" };

afterEach(() => setFormatLocale("en"));

describe("isLocalRef", () => {
  it("is true only for a local ref", () => {
    expect(isLocalRef("local:f3k9a")).toBe(true);
    expect(isLocalRef("tidal:9")).toBe(false);
    expect(isLocalRef(null)).toBe(false);
    expect(isLocalRef(undefined)).toBe(false);
  });
});

describe("a surface's readout of the playing stream (V2-D18)", () => {
  it("gives a local file its format line in place of the TIDAL tier", () => {
    expect(localStreamLine("local:f3k9a", local)).toBe("FLAC · 96 kHz · 24-bit");
  });

  it("reads 'Format unknown' for a local file before its stream opens", () => {
    expect(localStreamLine("local:f3k9a", null)).toBe("Format unknown");
  });

  it("leaves a TIDAL stream, or no playing item, to the TIDAL readout, unchanged", () => {
    expect(localStreamLine("tidal:9", tidal)).toBeNull();
    expect(localStreamLine(null, tidal)).toBeNull();
    expect(localStreamLine(undefined, null)).toBeNull();
    expect(formatQuality(tidal, "compact", "lossless")).toBe("MAX");
    expect(formatQuality(tidal, "detailed", "lossless")).toBe("24-bit / 96 kHz / 4608 kbps");
  });

  it("gives the quality menu's note the line in place of the codec, with no spec", () => {
    expect(localStreamNote(local)).toEqual({ codec: "FLAC · 96 kHz · 24-bit", spec: null });
    expect(localStreamNote(null)).toBeNull();
  });

  it("keeps the player bar's plate for a local file on the line, with no spec", () => {
    expect(localQualityPlate(local)).toEqual({ tier: "FLAC · 96 kHz · 24-bit", spec: null, max: false });
  });

  it("writes the line in the UI's number format", () => {
    setFormatLocale("de");
    expect(localStreamLine("local:f3k9a", { ...local, sample_rate: 44_100, bit_depth: 16 })).toBe(
      "FLAC · 44,1 kHz · 16-bit",
    );
  });
});
