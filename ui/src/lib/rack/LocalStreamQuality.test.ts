// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/svelte";
import type { DeckFace, StreamMeta } from "../api";
import type { Favorites } from "../favorites.svelte";
import type { Mini } from "../mini.svelte";
import type { Nav } from "../nav.svelte";
import type { Toasts } from "../toasts.svelte";
import { fakePlayer, queueItem } from "../test/fakes";
import AmpUnit from "./AmpUnit.svelte";
import DeckUnit from "./DeckUnit.svelte";
import RackMini from "./RackMini.svelte";

// The units read the API only on use, so every call answers null here.
vi.mock("../api", () => ({ api: new Proxy({}, { get: () => vi.fn(async () => null) }) }));
// Meters, knobs, covers and the queue are drawn in the browser; these tests read the units' text.
vi.mock("./meters/Meters.svelte", () => ({ default: () => {} }));
vi.mock("./meters/BarMeter.svelte", () => ({ default: () => {} }));
vi.mock("./VolumeKnob.svelte", () => ({ default: () => {} }));
vi.mock("../components/Cover.svelte", () => ({ default: () => {} }));
vi.mock("../components/QueueRail.svelte", () => ({ default: () => {} }));
vi.mock("./levels.svelte", () => ({ levels: { use: () => () => {}, snapshot: {} } }));

afterEach(cleanup);

const flac: StreamMeta = {
  quality: null,
  codec: "flac",
  sample_rate: 96_000,
  bit_depth: 24,
  channels: 2,
  bitrate_kbps: 4_608,
};
const tidal: StreamMeta = { ...flac, quality: "max" };
const localTrack = queueItem("local:f3k9a");
const tidalTrack = queueItem(1);
const LINE = "FLAC · 96 kHz · 24-bit";

const nav = () => ({ toggleNowPlaying: vi.fn(), goto: vi.fn() }) as unknown as Nav;
const favorites = () => ({ hasTrack: () => false, toggleTrack: vi.fn() }) as unknown as Favorites;
const toasts = () => ({ show: vi.fn() }) as unknown as Toasts;

function deck(state: Parameters<typeof fakePlayer>[0], face: DeckFace = "display") {
  render(DeckUnit, { player: fakePlayer(state), nav: nav(), favorites: favorites(), face, expanded: false });
}

describe("the Rack amp's status LED (V2-D18)", () => {
  it("shows a local file's format line in place of the tier, with no 24/96 badge", () => {
    render(AmpUnit, {
      player: fakePlayer({ current: localTrack, stream: flac, preferred_quality: "lossless" }),
      meters: "bars",
      toasts: toasts(),
    });
    expect(screen.getByText(LINE).getAttribute("title")).toBe(LINE);
    expect(screen.queryByText("24/96")).toBeNull();
    expect(screen.queryByText("LOSSLESS")).toBeNull();
  });

  it("reads 'Format unknown' for a local file before its stream opens", () => {
    render(AmpUnit, {
      player: fakePlayer({ current: localTrack, stream: null, preferred_quality: "lossless" }),
      meters: "bars",
      toasts: toasts(),
    });
    expect(screen.getByText("Format unknown")).toBeTruthy();
  });

  it("keeps a TIDAL stream's tier and its 24/96 badge", () => {
    render(AmpUnit, {
      player: fakePlayer({ current: tidalTrack, stream: tidal, preferred_quality: "lossless" }),
      meters: "bars",
      toasts: toasts(),
    });
    expect(screen.getByText("MAX").getAttribute("title")).toBeNull();
    expect(screen.getByText("24/96")).toBeTruthy();
  });
});

describe("the Rack deck's silkscreen and display annotation (V2-D18)", () => {
  it("shows a local file's format line with no TIDAL legend", () => {
    deck({ current: localTrack, stream: flac, preferred_quality: "lossless" });
    expect(screen.getAllByText(LINE).length).toBeGreaterThan(0);
    expect(screen.queryByText(/TIDAL/)).toBeNull();
  });

  it("keeps the TIDAL legend and tier for a TIDAL stream", () => {
    deck({ current: tidalTrack, stream: tidal, preferred_quality: "lossless" });
    expect(screen.getByText("TIDAL · MAX")).toBeTruthy();
    expect(screen.getByText("TIDAL MAX")).toBeTruthy();
  });
});

describe("the Rack mini's silkscreen (V2-D18)", () => {
  it("shows a local file's format line, with the full line as its title", () => {
    render(RackMini, {
      player: fakePlayer({ current: localTrack, stream: flac, preferred_quality: "lossless" }),
      favorites: favorites(),
      mini: { exit: vi.fn() } as unknown as Mini,
    });
    expect(screen.getByText(LINE).getAttribute("title")).toBe(LINE);
    expect(screen.queryByText(/TIDAL/)).toBeNull();
  });

  it("keeps a TIDAL stream's tier, with no title", () => {
    render(RackMini, {
      player: fakePlayer({ current: tidalTrack, stream: tidal, preferred_quality: "lossless" }),
      favorites: favorites(),
      mini: { exit: vi.fn() } as unknown as Mini,
    });
    expect(screen.getByText("MAX").getAttribute("title")).toBeNull();
  });
});
