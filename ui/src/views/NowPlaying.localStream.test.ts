// @vitest-environment jsdom
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/svelte";
import type { StreamMeta } from "../lib/api";
import type { Nav } from "../lib/nav.svelte";
import { fakePlayer, queueItem } from "../lib/test/fakes";
import NowPlaying from "./NowPlaying.svelte";

vi.mock("../lib/api", () => ({
  api: {
    getLyrics: vi.fn(async () => ({ track_id: 1, source: "tidal", synced: false, rtl: false, lines: [] })),
    getTrack: vi.fn(async () => null),
    getTrackCredits: vi.fn(async () => ({ roles: [] })),
  },
}));

beforeAll(() => {
  // jsdom gaps the view touches at mount (the same as NowPlaying.test.ts).
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
  Element.prototype.animate ??= function () {
    return {
      cancel() {},
      finish() {},
      onfinish: null,
      finished: Promise.resolve(),
      currentTime: 0,
      playState: "finished",
    } as unknown as Animation;
  };
  Element.prototype.getAnimations ??= () => [];
});

afterEach(cleanup);

function nav(): Nav {
  return { closeNowPlaying: vi.fn(), goto: vi.fn() } as unknown as Nav;
}

const localFlac: StreamMeta = {
  quality: null,
  codec: "flac",
  sample_rate: 96_000,
  bit_depth: 24,
  channels: 2,
  bitrate_kbps: 4_608,
};
const tidalFlac: StreamMeta = { ...localFlac, quality: "max" };

describe("Now Playing's badges for a local file (V2-D18)", () => {
  it("shows the format line as its badge, with no TIDAL tier and no detail badge", async () => {
    render(NowPlaying, {
      player: fakePlayer({
        current: { ...queueItem(1), track_id: "local:f3k9a" },
        stream: localFlac,
        preferred_quality: "lossless",
      }),
      nav: nav(),
      qualityDisplay: "compact",
    });
    await waitFor(() => expect(screen.getByText("FLAC · 96 kHz · 24-bit")).toBeTruthy());
    expect(document.querySelector(".badge.muted")).toBeNull();
    expect(document.querySelector(".badge.max")).toBeNull();
    expect(screen.queryByText("LOSSLESS")).toBeNull();
  });

  it("keeps a TIDAL stream's tier badge and its detailed badge", async () => {
    render(NowPlaying, {
      player: fakePlayer({ stream: tidalFlac, preferred_quality: "lossless" }),
      nav: nav(),
      qualityDisplay: "compact",
    });
    await waitFor(() => expect(document.querySelector(".badge.max")?.textContent).toBe("MAX"));
    expect(document.querySelector(".badge.muted")?.textContent).toBe("24-bit / 96 kHz / 4608 kbps");
  });
});
