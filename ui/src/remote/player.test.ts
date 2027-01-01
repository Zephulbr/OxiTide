// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { LyricsDto } from "../lib/api";
import Sheet from "./components/Sheet.svelte";
import { DECK, noStandIns, openPlayer, playing, round, song, standInForLayout, stroke } from "./playerFixture";
import { coverShape } from "./shape.svelte";

/// What a finger, a key and a tap do in the open player.

const settled = (ms = 0) => new Promise((resolve) => setTimeout(resolve, ms));
const slider = (name: string) => screen.getByRole("slider", { name });
const button = (name: string | RegExp) => screen.getByRole("button", { name });
const face = () => within(document.querySelector<HTMLElement>(".face")!);
const sent = (fn: unknown) => vi.mocked(fn as (...args: unknown[]) => unknown).mock.calls.map((call) => call[0]);

beforeEach(() => {
  standInForLayout();
  coverShape.choose("pc");
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  noStandIns();
});

describe("the volume", () => {
  it("goes up with a turn, past the top, and tells the PC the end", async () => {
    const { api, store } = openPlayer({ volume: 0.4 });
    stroke(".turner", round(-20, 20));
    await settled();
    expect(store.state!.volume).toBeGreaterThan(0.6);
    expect(sent(api.setVolume).pop()).toBe(store.state!.volume);
    expect(slider("Volume").getAttribute("aria-valuenow")).toBe(String(Math.round(store.state!.volume * 100)));
    expect(api.next).not.toHaveBeenCalled();
  });

  it("goes down the other way, and ends at 0 and at 100", async () => {
    const { store } = openPlayer({ volume: 0.5 });
    stroke(".turner", round(120, 90));
    expect(store.state!.volume).toBeLessThan(0.3);
    stroke(".turner", round(90, -60));
    expect(store.state!.volume).toBe(0);
    stroke(".turner", round(-60, 120));
    expect(store.state!.volume).toBe(1);
    // Straight back: what went over the end does not have to come back first.
    stroke(".turner", round(120, 110));
    expect(store.state!.volume).toBeLessThan(0.95);
  });

  it("is only a turn: a finger from the middle, or a quick one, does what it does elsewhere", () => {
    const { api, onsettle } = openPlayer();
    stroke(".turner", [
      [DECK.x, DECK.y],
      [DECK.x, DECK.y + 60],
      [DECK.x, DECK.y + 400],
    ]);
    expect(onsettle).toHaveBeenLastCalledWith(false, true);
    // Across the top, where a slow one would turn.
    const y = DECK.y - DECK.size * 0.4;
    stroke(".turner", [[DECK.x + 60, y], [DECK.x + 20, y], [DECK.x - 80, y]], { every: 16 });
    expect(api.setVolume).not.toHaveBeenCalled();
  });

  it("has keys after a tap on the cover, which go when it is tapped again", async () => {
    const { store } = openPlayer({ volume: 0.5 });
    const tap = { clientX: DECK.x + 5, clientY: DECK.y };
    expect(screen.queryByRole("button", { name: "Louder" })).toBeNull();
    await fireEvent.click(slider("Volume"), tap);
    await fireEvent.click(button("Louder"));
    await fireEvent.click(button("Louder"));
    expect(store.state!.volume).toBe(0.54);
    await fireEvent.click(button("Quieter"));
    expect(store.state!.volume).toBe(0.52);
    await fireEvent.click(button("Mute (volume 52%)"));
    expect(store.state!.volume).toBe(0);
    await fireEvent.click(button("Unmute"));
    expect(store.state!.volume).toBe(0.52);
    await fireEvent.click(slider("Volume"), tap);
    expect(screen.queryByRole("button", { name: "Louder" })).toBeNull();
  });

  it("does nothing for a tap beside the round cover", async () => {
    openPlayer();
    const corner = DECK.size / 2 - 4;
    await fireEvent.click(slider("Volume"), { clientX: DECK.x + corner, clientY: DECK.y + corner });
    expect(screen.queryByRole("button", { name: "Louder" })).toBeNull();
    // A sleeve has its corners.
    coverShape.choose("sleeve");
    await settled();
    await fireEvent.click(slider("Volume"), { clientX: DECK.x + corner, clientY: DECK.y + corner });
    expect(button("Louder")).toBeTruthy();
  });

  it("goes by arrow keys, and stops at both ends", async () => {
    const { api, store } = openPlayer({ volume: 0.93 });
    for (const key of ["ArrowUp", "ArrowRight"]) await fireEvent.keyDown(slider("Volume"), { key });
    expect(store.state!.volume).toBe(1);
    await fireEvent.keyDown(slider("Volume"), { key: "ArrowDown" });
    expect(store.state!.volume).toBe(0.95);
    expect(sent(api.setVolume)).toEqual([0.98, 1, 0.95]);
  });

  it("says so when the PC's is fixed, and changes nothing", async () => {
    const { api, actions } = openPlayer({ volumeFixed: true, volume: 0.3 });
    const cover = slider("Volume fixed at 100% in exclusive mode");
    expect([cover.getAttribute("aria-disabled"), cover.getAttribute("aria-valuenow")]).toEqual(["true", "100"]);
    await fireEvent.click(cover, { clientX: DECK.x, clientY: DECK.y });
    expect(actions.toast).toContain("set the level on your DAC");
    actions.toast = "";
    stroke(".turner", round(-20, 20));
    expect(actions.toast).toContain("set the level on your DAC");
    expect(screen.queryByRole("button", { name: "Louder" })).toBeNull();
    await fireEvent.keyDown(cover, { key: "ArrowDown" });
    expect(api.setVolume).not.toHaveBeenCalled();
  });
});

describe("the seek line", () => {
  // 300 px for 200 s.
  it("tells the PC nothing before the finger lifts", async () => {
    const { api, store } = openPlayer();
    const finger = stroke(".seek", [[75, 500], [120, 500], [150, 500]], { lift: false });
    await settled();
    expect(api.seek).not.toHaveBeenCalled();
    expect(slider("Seek").getAttribute("aria-valuetext")).toBe("1:40 of 3:20");
    expect(store.state!.positionMs).toBe(50_000);
    finger.lift();
    expect(sent(api.seek)).toEqual([100_000]);
    expect(store.state!.positionMs).toBe(100_000);
  });

  it("goes to where it is tapped", () => {
    const { api } = openPlayer();
    stroke(".seek", [[225, 500]]);
    expect(sent(api.seek)).toEqual([150_000]);
  });

  it("drops the seek when the track changes meanwhile, or the system takes the finger", async () => {
    const { api, store } = openPlayer();
    const first = stroke(".seek", [[75, 500], [150, 500]], { lift: false });
    store.applyState(
      playing({ current: { trackId: "tidal:3", title: "Song 3", artist: "A", album: "B", cover: null, durationSecs: 200 }, currentIndex: 2, positionMs: 0 }),
      false,
    );
    await settled();
    expect(slider("Seek").getAttribute("aria-valuenow")).toBe("0");
    first.lift();
    stroke(".seek", [[75, 500], [150, 500]], { lift: false }).lose();
    expect(api.seek).not.toHaveBeenCalled();
  });

  it("leaves a finger that goes down to the player", () => {
    const { api, onsettle } = openPlayer();
    stroke(".seek", [[75, 300], [75, 360], [75, 700]]);
    expect(onsettle).toHaveBeenCalledWith(false, true);
    expect(api.seek).not.toHaveBeenCalled();
  });

  it("seeks by keys, once they rest", async () => {
    vi.useFakeTimers();
    const { api } = openPlayer();
    for (const key of ["ArrowRight", "ArrowRight", "ArrowLeft"]) await fireEvent.keyDown(slider("Seek"), { key });
    expect(slider("Seek").getAttribute("aria-valuenow")).toBe("55");
    expect(api.seek).not.toHaveBeenCalled();
    vi.advanceTimersByTime(300);
    await fireEvent.keyDown(slider("Seek"), { key: "Home" });
    vi.advanceTimersByTime(300);
    expect(sent(api.seek)).toEqual([55_000, 0]);
  });
});

describe("a swipe on the cover", () => {
  const across = (dx: number) =>
    stroke(".turner", [[DECK.x, DECK.y], [DECK.x + dx / 4, DECK.y], [DECK.x + dx / 2, DECK.y], [DECK.x + dx, DECK.y]]);

  it("goes on to the right and back to the left, shown at once", async () => {
    const { api, store } = openPlayer();
    await waitFor(() => expect(store.queueItem(2)).toBeTruthy());
    across(200);
    expect(api.next).toHaveBeenCalledOnce();
    expect(store.state!.current!.title).toBe("Song 3");
    across(-200);
    expect(sent(api.queueJump)).toEqual([1]);
    expect(store.state!.current!.title).toBe("Song 2");
  });

  it("does nothing at the end of the queue, while the key asks the PC", async () => {
    const { api } = openPlayer({ currentIndex: 2, current: { trackId: "tidal:3", title: "Song 3", artist: "A", album: "B", cover: null, durationSecs: 200 } });
    await fireEvent.click(face().getByRole("button", { name: "Next" }));
    expect(api.next).toHaveBeenCalledOnce();
    across(200);
    expect(api.next).toHaveBeenCalledOnce();
  });
});

describe("what comes next", () => {
  const tile = () => document.querySelector<HTMLElement>(".next")!;

  it.each([
    ["the row after it", {}, "Song 3"],
    ["the same one again", { repeat: "one" }, "Song 2"],
    ["the first one, round the end", { repeat: "all", currentIndex: 2 }, "Song 1"],
    ["nothing, at the end", { currentIndex: 2 }, "The queue ends here"],
  ] as const)("is %s", async (_what, patch, text) => {
    openPlayer(patch);
    await waitFor(() => expect(tile().textContent).toContain(text));
  });

  it("opens the queue in the player, and the chevron leads back to the cover", async () => {
    const { nav, shell } = openPlayer();
    const show = vi.spyOn(nav, "show");
    await waitFor(() => expect(tile().getAttribute("aria-label")).toBe("Up next: Song 3. Open the queue"));
    await fireEvent.click(tile());
    expect(show).toHaveBeenCalledWith("panel");
    await screen.findByRole("button", { name: "Remove Song 3" });
    expect(shell.panel.at).toBe(1);
    expect(document.querySelector<HTMLElement>(".face")!.inert).toBe(true);
    await fireEvent.click(button("Lyrics"));
    await screen.findByText("No lyrics for this track.");
    // The queue stays where it was beside them, and nobody gets there.
    expect(button("Remove Song 3").closest<HTMLElement>(".one")!.inert).toBe(true);
    expect(screen.queryByRole("button", { name: "More for the queue" })).toBeNull();
    await fireEvent.click(button("Back to the cover"));
    await waitFor(() => expect(shell.panel.at).toBe(0));
    expect(nav.has("player")).toBe(true);
    expect(button("Close Now Playing")).toBeTruthy();
  });

  it("comes up with the finger too, and goes down with it", async () => {
    const { nav } = openPlayer();
    stroke(".next", [[100, 760], [100, 700], [100, 300]]);
    await screen.findByRole("button", { name: "Remove Song 3" });
    expect(nav.has("panel")).toBe(true);
    stroke(".parked", [[100, 90], [100, 160], [100, 600]]);
    await waitFor(() => expect(nav.has("panel")).toBe(false));
    expect(nav.has("player")).toBe(true);
  });

  /// A finger along what `selector` finds, on a screen of 384.
  const along = (selector: string, dx: number, every = 40) =>
    stroke(selector, [[200, 500], [200 + dx / 4, 500], [200 + dx / 2, 502], [200 + dx, 503]], { every });
  const chosen = () => document.querySelector('.seg [aria-pressed="true"]')!.textContent;

  it("gives way to the lyrics with a finger to the left, and is back with one to the right", async () => {
    const { api, nav } = openPlayer();
    await fireEvent.click(tile());
    await screen.findByRole("button", { name: "Remove Song 3" });
    expect(api.getLyrics).not.toHaveBeenCalled();
    along(".list .row .main", -200);
    await screen.findByText("No lyrics for this track.");
    expect(chosen()).toBe("Lyrics");
    expect(document.querySelector<HTMLElement>(".panes")!.style.transform).toBe("translateX(-50.000%)");
    // There is nothing further that way.
    along(".lyrics", -200);
    expect(chosen()).toBe("Lyrics");
    along(".lyrics", 200);
    await waitFor(() => expect(chosen()).toBe("Queue"));
    expect(document.querySelector<HTMLElement>(".panes")!.style.transform).toBe("");
    expect(api.getLyrics).toHaveBeenCalledOnce();
    // The keys under them lead there too, and down with them.
    along(".seg", -200);
    await waitFor(() => expect(chosen()).toBe("Lyrics"));
    stroke(".seg", [[200, 700], [200, 740], [200, 790]]);
    await waitFor(() => expect(nav.has("panel")).toBe(false));
    expect(api.next).not.toHaveBeenCalled();
    expect(api.queueJump).not.toHaveBeenCalled();
  });

  it("goes down with a finger from its top, and scrolls from anywhere else", async () => {
    const { nav } = openPlayer();
    await fireEvent.click(tile());
    await screen.findByRole("button", { name: "Remove Song 3" });
    const box = document.querySelector<HTMLElement>(".panel .scroller")!;
    const pull = () => stroke(".list .row .main", [[200, 300], [200, 360], [200, 700]]);
    box.scrollTop = 40;
    await fireEvent.scroll(box);
    pull();
    await settled(20);
    expect(nav.has("panel")).toBe(true);
    box.scrollTop = 0;
    await fireEvent.scroll(box);
    pull();
    await waitFor(() => expect(nav.has("panel")).toBe(false));
    expect(nav.has("player")).toBe(true);
  });

  it("stays when the finger goes a little way, up or down, or along a row's handle", async () => {
    const { api } = openPlayer();
    Object.assign(HTMLElement.prototype, { setPointerCapture() {} });
    await fireEvent.click(tile());
    await screen.findByRole("button", { name: "Remove Song 3" });
    along(".list .row", -60, 200);
    stroke(".list .row", [[200, 500], [200, 440], [180, 300]]);
    along(".list .handle", -200);
    await settled();
    expect(chosen()).toBe("Queue");
    expect(document.querySelector<HTMLElement>(".panes")!.style.transform).toBe("");
    // Over the list the same finger goes to another song.
    along(".parked", 200);
    expect(api.next).toHaveBeenCalledOnce();
    expect(chosen()).toBe("Queue");
  });

  it("is cleared only after a question, and what plays goes on", async () => {
    const { api, context } = openPlayer();
    render(Sheet, { context });
    await fireEvent.click(tile());
    await fireEvent.click(button("More for the queue"));
    await fireEvent.click(button("Clear what comes next"));
    expect(screen.getByRole("dialog", { name: "Clear what comes next?" }).textContent).toContain("The current track plays on.");
    expect(api.queueClearNext).not.toHaveBeenCalled();
    await fireEvent.click(button("Clear what comes next"));
    expect(api.queueClearNext).toHaveBeenCalledOnce();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("cannot be cleared where nothing comes", async () => {
    const { context } = openPlayer({ currentIndex: 2 });
    render(Sheet, { context });
    await fireEvent.click(tile());
    await fireEvent.click(button("More for the queue"));
    expect((button("Clear what comes next") as HTMLButtonElement).disabled).toBe(true);
  });
});

describe("the lyrics", () => {
  const timed: LyricsDto = {
    track_id: "tidal:2",
    source: "tidal",
    synced: true,
    rtl: false,
    lines: [
      { time_ms: 10_000, text: "First line" },
      { time_ms: 40_000, text: "Second line" },
      { time_ms: 90_000, text: "Third line" },
    ],
  };
  async function open(lyrics: LyricsDto) {
    const opened = openPlayer({}, { getLyrics: vi.fn(async () => lyrics) as never });
    await fireEvent.click(face().getByRole("button", { name: "Lyrics" }));
    await screen.findByText("Second line");
    return opened;
  }
  const sung = () => document.querySelector(".lyrics [aria-current]")?.textContent?.trim();
  async function scrollLyrics(dx = 4, dy = -40) {
    const box = document.querySelector(".lyrics")!;
    await fireEvent.touchStart(box, { touches: [{ clientX: 200, clientY: 400 }] });
    await fireEvent.touchMove(box, { touches: [{ clientX: 200 + dx, clientY: 400 + dy }] });
  }

  it("mark the line that is sung, and a tap on another goes there", async () => {
    const { api } = await open(timed);
    await waitFor(() => expect(sung()).toBe("Second line"));
    await fireEvent.click(button("Third line"));
    expect(sent(api.seek)).toEqual([90_000]);
    await waitFor(() => expect(sung()).toBe("Third line"));
  });

  it("stop following when keys go to one of the lines, and not when a finger does", async () => {
    await open(timed);
    const line = document.querySelector<HTMLElement>(".lyrics li button")!;
    let ring = false;
    const matches = line.matches.bind(line);
    line.matches = (selector) => (selector === ":focus-visible" ? ring : matches(selector));
    await fireEvent.focusIn(line);
    expect(screen.queryByRole("button", { name: "Follow the song" })).toBeNull();
    ring = true;
    await fireEvent.focusIn(line);
    expect(button("Follow the song")).toBeTruthy();
  });

  it("stop following when they are scrolled, until the key is tapped", async () => {
    await open(timed);
    expect(screen.queryByRole("button", { name: "Follow the song" })).toBeNull();
    await scrollLyrics();
    await fireEvent.click(button("Follow the song"));
    expect(screen.queryByRole("button", { name: "Follow the song" })).toBeNull();
  });

  it("go on following when the finger only goes to the queue", async () => {
    await open(timed);
    await scrollLyrics(-60, 20);
    expect(screen.queryByRole("button", { name: "Follow the song" })).toBeNull();
  });

  it("are asked for again only for another song, and not while the queue shows", async () => {
    const { api, store } = await open(timed);
    const to = (id: number) =>
      store.applyState(playing({ current: { trackId: `tidal:${id}`, title: `Song ${id}`, artist: "A", album: "B", cover: null, durationSecs: 200 }, currentIndex: id - 1 }), false);
    await fireEvent.click(button("Queue"));
    await fireEvent.click(button("Lyrics"));
    await settled();
    expect(api.getLyrics).toHaveBeenCalledOnce();
    await fireEvent.click(button("Queue"));
    to(3);
    await settled();
    expect(api.getLyrics).toHaveBeenCalledOnce();
    await fireEvent.click(button("Lyrics"));
    await settled();
    expect(sent(api.getLyrics)).toEqual(["tidal:2", "tidal:3"]);
  });

  it("are only text without times", async () => {
    await open({ ...timed, synced: false, lines: timed.lines.map((line) => ({ ...line, time_ms: null })) });
    expect(screen.queryByRole("button", { name: "Second line" })).toBeNull();
    await scrollLyrics();
    expect(screen.queryByRole("button", { name: "Follow the song" })).toBeNull();
  });
});

describe("the cover's shape", () => {
  const isSleeve = () => document.querySelector(".player")!.classList.contains("sleeve");

  it("is the PC's, unless Remote settings say otherwise", async () => {
    const { store, context } = openPlayer({ coverShape: "sleeve" });
    render(Sheet, { context });
    expect(isSleeve()).toBe(true);
    store.applyState(playing({ coverShape: "disc" }), false);
    await settled();
    expect(isSleeve()).toBe(false);

    await fireEvent.click(button("More"));
    await fireEvent.click(button("Remote settings"));
    const shapes = within(screen.getByRole("group", { name: "Cover shape in the player" }));
    expect(shapes.getByRole("button", { pressed: true }).textContent).toContain("Now: Disc");
    await fireEvent.click(shapes.getByRole("button", { name: "Sleeve" }));
    expect(isSleeve()).toBe(true);
    expect(localStorage.getItem("oxi.coverShape")).toBe("sleeve");
    expect(button("Done")).toBeTruthy();
  });

  it("is a record while an older PC does not say", () => {
    openPlayer();
    expect(isSleeve()).toBe(false);
  });
});

describe("what the player says", () => {
  it("has the quality in its header and the E beside the title", async () => {
    openPlayer({
      current: { trackId: "tidal:2", title: "Song 2", artist: "A", album: "B", cover: null, durationSecs: 200, explicit: true, audioQuality: "max" },
      stream: { sampleRate: 96_000, bitDepth: 24 } as never,
      bitPerfect: true,
    });
    expect(document.querySelector("header")!.textContent).toMatch(/MAX\s*24-bit \/ 96 kHz\s*BIT-PERFECT/);
    expect(document.querySelector("h1")!.textContent).toBe("Song 2E");
  });

  it("leads to the album and the artist its row in the queue names, without asking TIDAL about a file", async () => {
    const file = song(2, { track_id: "local:abc", artist_refs: [{ ref: "local:band1", name: "Artist 2" }], album_id: "local:rec1" });
    const current = { trackId: "local:abc" as const, title: "Song 2", artist: "Artist 2", album: "Album", cover: null, durationSecs: 200 };
    const { api, context } = openPlayer({ current }, {}, [song(1), file, song(3)]);
    await waitFor(() => expect(face().getByRole("link", { name: "Album" }).getAttribute("href")).toBe("#/local/album/rec1"));
    expect(face().getByRole("link", { name: "Artist 2" }).getAttribute("href")).toBe("#/local/artist/band1");
    expect(api.getTrack).not.toHaveBeenCalled();
    render(Sheet, { context });
    await fireEvent.click(button("More"));
    expect(button("Go to album")).toBeTruthy();
    expect(button("Go to artist")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Track radio" })).toBeNull();
  });

  it("offers something to play when nothing is", () => {
    openPlayer({ current: null, currentIndex: null }, {}, []);
    expect(screen.getByText("Nothing is playing on the PC.")).toBeTruthy();
    expect(screen.queryByRole("slider")).toBeNull();
  });

  it("names a queue of another source like any other", async () => {
    openPlayer({}, {}, [song(1), song(2), song(3, { track_id: "local:abc", title: "From a file" })]);
    await waitFor(() => expect(document.querySelector(".next")!.textContent).toContain("From a file"));
  });
});
