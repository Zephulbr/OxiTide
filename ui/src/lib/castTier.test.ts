import { describe, expect, it, vi } from "vitest";
import type { PlaybackState, Quality, Track } from "./api";
import { cappedTier, createCastTier, trackRank } from "./castTier.svelte";
import { queueItem } from "./test/fakes";

const track = (audioQuality: string | null, tags: string[] = []) =>
  ({ audioQuality, mediaMetadata: { tags } }) as unknown as Track;
const CAST = { device_id: "txt-den", device_name: "Den" };
const state = (preferred: Quality, id: number | `local:${string}` = 1, casting = true) =>
  ({
    cast: casting ? CAST : undefined,
    preferred_quality: preferred,
    current: queueItem(id),
  }) as Pick<PlaybackState, "cast" | "preferred_quality" | "current">;

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("the cast quality line's tier", () => {
  it("reads a track's best tier, the HiRes tag first", () => {
    expect(trackRank(track("LOSSLESS", ["HIRES_LOSSLESS"]))).toBe(3);
    expect(trackRank(track("HI_RES_LOSSLESS"))).toBe(3);
    expect(trackRank(track("LOSSLESS"))).toBe(2);
    expect(trackRank(track("HIGH"))).toBe(1);
    expect(trackRank(track(null))).toBeNull();
    expect(trackRank(track("SOMETHING"))).toBeNull();
  });

  it("is the lower of the track's tier and the cast's setting", () => {
    expect(cappedTier(3, "max")).toBe("MAX");
    expect(cappedTier(3, "lossless")).toBe("LOSSLESS");
    expect(cappedTier(2, "max")).toBe("LOSSLESS");
    expect(cappedTier(3, "high")).toBe("AAC");
    expect(cappedTier(1, "max")).toBe("AAC");
    expect(cappedTier(2, "low")).toBe("AAC");
  });

  it("asks TIDAL once per track, and keeps the setting the cast began with", async () => {
    const getTrack = vi.fn(async () => track("LOSSLESS", ["HIRES_LOSSLESS"]));
    const tier = createCastTier(getTrack);
    tier.observe(state("lossless"));
    expect(tier.label(state("lossless"))).toBeNull();
    await settle();
    tier.observe(state("max"));
    // The setting moved mid-cast: the device keeps what it was loaded with.
    expect(tier.label(state("max"))).toBe("LOSSLESS");
    expect(getTrack).toHaveBeenCalledTimes(1);
    // The next cast takes the new setting.
    tier.observe(state("max", 1, false));
    tier.observe(state("max"));
    expect(tier.label(state("max"))).toBe("MAX");
  });

  it("says nothing while the PC plays, and never asks for a Local track", async () => {
    const getTrack = vi.fn(async () => track("LOSSLESS"));
    const tier = createCastTier(getTrack);
    tier.observe(state("max", 1, false));
    tier.observe(state("max", "local:abc"));
    await settle();
    expect(getTrack).not.toHaveBeenCalled();
    expect(tier.label(state("max", "local:abc"))).toBeNull();
    expect(tier.label(state("max", 1, false))).toBeNull();
  });

  it("asks again after a failed read", async () => {
    const getTrack = vi.fn<(id: number) => Promise<Track>>().mockRejectedValueOnce("offline");
    getTrack.mockResolvedValue(track("HIGH"));
    const tier = createCastTier(getTrack);
    tier.observe(state("max"));
    await settle();
    expect(tier.label(state("max"))).toBeNull();
    tier.observe(state("max"));
    await settle();
    expect(tier.label(state("max"))).toBe("AAC");
  });
});
