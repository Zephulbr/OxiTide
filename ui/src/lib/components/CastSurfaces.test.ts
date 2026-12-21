// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import type { Favorites } from "../favorites.svelte";
import type { Mini } from "../mini.svelte";
import type { Nav } from "../nav.svelte";
import type { Toasts } from "../toasts.svelte";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
vi.mock("../rack/meters/Meters.svelte", () => ({ default: () => {} }));
vi.mock("../rack/meters/BarMeter.svelte", () => ({ default: () => {} }));
vi.mock("../rack/VolumeKnob.svelte", () => ({ default: () => {} }));
vi.mock("./Cover.svelte", () => ({ default: () => {} }));
vi.mock("../rack/levels.svelte", () => ({ levels: { use: () => () => {}, snapshot: {} } }));

import { cast } from "../cast.svelte";
import { castStart } from "../castStart.svelte";
import AmpUnit from "../rack/AmpUnit.svelte";
import DeckUnit from "../rack/DeckUnit.svelte";
import DeckVfd from "../rack/DeckVfd.svelte";
import EqUnit from "../rack/EqUnit.svelte";
import { createCastBackend, type CastBackend } from "../test/castBackend";
import { fakePlayer, queueItem } from "../test/fakes";
import Mini_ from "../../views/Mini.svelte";
import CastNotApplied from "./settings/CastNotApplied.svelte";
import QueueRail from "./QueueRail.svelte";

const CAST = { device_id: "txt-den", device_name: "Den" };
const NOT_APPLIED = "Not applied while casting";

globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;

let backend: CastBackend;
const favorites = () => ({ hasTrack: () => false, toggleTrack: vi.fn() }) as unknown as Favorites;
const toasts = () => ({ show: vi.fn() }) as unknown as Toasts;

beforeEach(() => {
  backend = createCastBackend();
  backend.extra.get_dsp_settings = () => null;
  mocks.invoke.mockImplementation(backend.invoke);
  mocks.listen.mockImplementation(backend.listen);
  cast.reset();
  castStart.reset();
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("the queue while casting", () => {
  const queue = [queueItem(1), queueItem("local:a"), { ...queueItem("local:b"), autoplay: true }];

  it("marks Local rows as not on the device", () => {
    render(QueueRail, { player: fakePlayer({ queue, cast: CAST }) });
    expect(screen.getAllByText("Not on Den")).toHaveLength(2);
    expect(screen.getByRole("button", { name: "Track local:a — Artist (not on Den)" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Track 1 — Artist" })).toBeTruthy();
    const rows = screen.getAllByRole("listitem");
    expect(rows.map((row) => row.classList.contains("off-device"))).toEqual([false, true, true]);
  });

  it("marks nothing while the PC plays", () => {
    render(QueueRail, { player: fakePlayer({ queue }) });
    expect(screen.queryByText(/Not on/)).toBeNull();
    expect(screen.getByRole("button", { name: "Track local:a — Artist" })).toBeTruthy();
  });
});

describe("the Rack's faceplate while casting", () => {
  it("lights CAST, names the device on the display and stops from its key", async () => {
    render(DeckVfd, { player: fakePlayer({ cast: CAST, crossfade_ms: 4000 }) });
    expect(screen.getByRole("status").textContent).toBe("Den");
    expect(screen.getByText("CAST").classList.contains("on")).toBe(true);
    expect(screen.queryByText("XFADE")).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Stop casting to Den" }));
    expect(backend.sent("stop_cast")).toEqual([{ keepPlaying: false }]);
  });

  // T68: the display line says the device is starting while the engine reports it waiting.
  it("says the device is starting on the display", () => {
    render(DeckVfd, { player: fakePlayer({ cast: CAST, buffering: true }) });
    expect(screen.getByRole("status").textContent).toBe("Starting on Den…");
  });

  it("is as before while the PC plays", () => {
    render(DeckVfd, { player: fakePlayer() });
    expect(screen.queryByText("CAST")).toBeNull();
    expect(screen.getByText("XFADE")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Stop casting/ })).toBeNull();
  });

  it("shows no stream's format on the deck and the amp", () => {
    render(DeckUnit, {
      player: fakePlayer({ cast: CAST }),
      nav: { toggleNowPlaying: vi.fn() } as unknown as Nav,
      favorites: favorites(),
      face: "display",
      expanded: false,
    });
    expect(screen.getByText("TIDAL · CAST")).toBeTruthy();
    expect(screen.queryByText("SHRD")).toBeNull();
    cleanup();
    render(AmpUnit, { player: fakePlayer({ cast: CAST }), meters: "bars", toasts: toasts() });
    expect(screen.getByText(NOT_APPLIED)).toBeTruthy();
  });

  it("says the equalizer is not applied", () => {
    render(EqUnit, { toasts: toasts(), casting: true });
    expect(screen.getByText(NOT_APPLIED)).toBeTruthy();
    cleanup();
    render(EqUnit, { toasts: toasts() });
    expect(screen.queryByText(NOT_APPLIED)).toBeNull();
  });
});

describe("the other surfaces", () => {
  it("words the settings cards' line", () => {
    render(CastNotApplied);
    expect(screen.getByText(NOT_APPLIED)).toBeTruthy();
  });

  it("shows the cast chip and its Stop in the mini player, under the track", async () => {
    const { container } = render(Mini_, {
      player: fakePlayer({ cast: CAST }),
      favorites: favorites(),
      mini: { queueOpen: false } as unknown as Mini,
    });
    expect(screen.getByText("Playing on Den")).toBeTruthy();
    // Whole, in its own line between the track and the seek (no `cast` container to shed it).
    const chip = container.querySelector(".cast-strip")!;
    expect(chip.parentElement?.classList.contains("cast")).toBe(true);
    expect(chip.parentElement?.previousElementSibling?.classList.contains("meta")).toBe(true);
    expect(screen.getByRole("button", { name: "Stop casting to Den" }).textContent?.trim()).toBe("Stop");
    await fireEvent.click(screen.getByRole("button", { name: "Stop casting to Den" }));
    expect(backend.sent("stop_cast")).toEqual([{ keepPlaying: false }]);
  });

  it("says the device is starting in the mini player's chip", () => {
    const { container } = render(Mini_, {
      player: fakePlayer({ cast: CAST, buffering: true }),
      favorites: favorites(),
      mini: { queueOpen: false } as unknown as Mini,
    });
    expect(screen.getByText("Starting on Den…")).toBeTruthy();
    expect(container.querySelector(".cast-strip")?.classList.contains("waiting")).toBe(true);
    expect(screen.getByRole("button", { name: "Stop casting to Den" })).toBeTruthy();
  });
});

// The bar's cast slot never goes below the compact chip, and the chip's guard (the rule
// that hides it) sits at that same floor (T68: 64px for the 32px chip). jsdom has no
// layout, so the sources are read; the widths were checked in a browser.
describe("the player bar's cast slot", () => {
  it("holds the compact chip's floor wherever the chip sheds", async () => {
    const bar = (await import("./PlayerBar.svelte?raw")).default;
    const strip = (await import("./CastStrip.svelte?raw")).default;
    const floor = /\.cast-slot \{[^}]*min-width: (\d+)px/.exec(bar)?.[1];
    const narrow = /\.cast-slot \{ flex: none; width: (\d+)px; \}/.exec(bar)?.[1];
    const guard = /@container cast \(width < (\d+)px\) \{\s*\.cast-strip \{\s*position: absolute/.exec(strip)?.[1];
    expect(floor).toBe("64");
    expect(narrow).toBe(floor);
    expect(guard).toBe(floor);
    // The compact chip: padding 10 + 16px mark + 7 gap + 24px key + 3 + the 1px border twice.
    expect(10 + 16 + 7 + 24 + 3 + 2).toBeLessThanOrEqual(Number(floor));
    expect(strip).toContain("height: 32px;");
  });
});

// Each processing card of Settings → Playback carries the line (Settings.svelte is too
// wide to mount here, so the source is read).
describe("Settings → Playback", () => {
  it("shows the line on the equalizer, volume leveling, crossfade and AutoMix", async () => {
    const source = (await import("../../views/Settings.svelte?raw")).default;
    const cards = source.split("<SettingsSection").filter((card) => card.includes("<CastNotApplied />"));
    expect(cards).toHaveLength(4);
    for (const [card, id] of [
      [cards[0], 'id="eq-preset"'],
      [cards[1], 'id="replaygain"'],
      [cards[2], 'id="crossfade"'],
      [cards[3], "<AutoMixPanel"],
    ]) {
      expect(card).toContain(id);
      expect(card).toContain("{#if player.state.cast}<CastNotApplied />{/if}");
    }
    // Autoplay keeps working during a cast, so its row comes before the line.
    expect(cards[2].indexOf('id="autoplay"')).toBeGreaterThan(-1);
    expect(cards[2].indexOf('id="autoplay"')).toBeLessThan(cards[2].indexOf("<CastNotApplied />"));
  });
});
