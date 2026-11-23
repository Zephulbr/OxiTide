import { describe, expect, it } from "vitest";
import type { RemoteState } from "../lib/api";
import { qualityBadges } from "./nowPlaying";

const localTrack = {
  trackId: "local:f3k9a",
  title: "One",
  artist: "Artist",
  album: "Album",
  durationSecs: 200,
  audioQuality: null,
};
const tidalTrack = { ...localTrack, trackId: "tidal:9", audioQuality: "max" };
const flac = { codec: "flac", sampleRate: 96000, bitDepth: 24, bitrateKbps: 4608 };

function state(current: unknown, stream: unknown): RemoteState {
  return { current, stream } as unknown as RemoteState;
}

describe("the phone's badge for a local file (V2-D18)", () => {
  it("shows the format line as the badge, with no detail", () => {
    expect(qualityBadges(state(localTrack, flac))).toEqual({ label: "FLAC · 96 kHz · 24-bit", detail: "" });
  });

  it("reads a lossy file as codec and bitrate", () => {
    expect(qualityBadges(state(localTrack, { codec: "aac", sampleRate: 44100, bitDepth: 0, bitrateKbps: 256 }))).toEqual({
      label: "AAC · 256 kbps",
      detail: "",
    });
  });

  it("shows no badge before its stream opens", () => {
    expect(qualityBadges(state(localTrack, null))).toBeNull();
  });

  it("keeps a TIDAL track's tier and detail", () => {
    expect(qualityBadges(state(tidalTrack, { sampleRate: 96000, bitDepth: 24 }))).toEqual({
      label: "MAX",
      detail: "24-bit / 96 kHz",
    });
  });
});
