// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import type { RowTrack } from "./convert";
import { fakeRemote } from "./pageFixture";
import { playing } from "./playerFixture";
import { SongList, type SongListOptions } from "./songList.svelte";

const row = (id: number): RowTrack => ({
  trackId: `tidal:${id}`,
  title: `Song ${id}`,
  artist: "Artist",
  album: "Album",
  cover: null,
  duration: 200,
  explicit: false,
  artistId: null,
  albumId: null,
});

function open(options: SongListOptions, ids = [1, 2, 3]) {
  const calls = { playPause: vi.fn(async () => {}), playPageItems: vi.fn(async () => {}) };
  const remote = fakeRemote(calls);
  const list = new SongList(remote, () => ids.map(row), options);
  return { ...remote, ...calls, list };
}

describe("a page's Play key", () => {
  it("pauses and goes on when this album is what plays", async () => {
    const { list, store, playPause, playPageItems } = open({ whole: true });
    expect([list.on, list.sounding]).toEqual([false, false]);
    store.applyState(playing({ playing: true }), true);
    expect([list.on, list.sounding]).toEqual([true, true]);
    await list.press();
    store.applyState(playing(), true);
    expect([list.on, list.sounding]).toEqual([true, false]);
    await list.press();
    expect([playPause.mock.calls.length, playPageItems.mock.calls.length]).toEqual([2, 0]);
  });

  it("plays the album when something else does", async () => {
    const { list, store, playPause, playPageItems } = open({ whole: true }, [7, 8]);
    store.applyState(playing({ playing: true }), true);
    await list.press();
    expect([playPause.mock.calls.length, playPageItems.mock.calls.length]).toEqual([0, 1]);
  });

  it("always plays the list where nearly everything is in it", async () => {
    const { list, store, playPause, playPageItems } = open({});
    store.applyState(playing({ playing: true }), true);
    expect([list.on, list.sounding]).toEqual([false, false]);
    await list.press();
    expect([playPause.mock.calls.length, playPageItems.mock.calls.length]).toEqual([0, 1]);
  });

  it("means the matches while a filter is on", async () => {
    const { list, store, playPause, playPageItems } = open({ whole: true });
    store.applyState(playing({ playing: true }), true);
    list.query = "song 3";
    await list.press();
    expect(playPause).not.toHaveBeenCalled();
    const [items] = playPageItems.mock.calls[0] as unknown as [{ id: number }[]];
    expect(items.map((it) => it.id)).toEqual([3, 1, 2]);
  });
});

describe("Play next", () => {
  const setup = (next: string, currentIndex: number | null = 4) => {
    const calls = {
      queuePlayNext: vi.fn(async () => {}),
      getState: vi.fn(async () => ({ currentIndex })),
      getQueuePage: vi.fn(async () => ({ items: [{ track_id: next }] })),
      queueRemove: vi.fn(async () => {}),
    };
    return { ...calls, ...fakeRemote(calls) };
  };

  it("can be taken back while the track is still next", async () => {
    const { actions, getQueuePage, queueRemove } = setup("tidal:1");
    await actions.playNext([row(1)]);
    expect([actions.toast, actions.toastKey?.label]).toEqual(["1 track plays next", "Undo"]);
    await actions.runToast();
    expect(getQueuePage).toHaveBeenCalledWith(5, 1);
    expect(queueRemove).toHaveBeenCalledWith(5);
    expect([actions.toast, actions.toastKey]).toEqual(["Taken out of the queue", null]);
  });

  it.each([
    ["another track is there now", "tidal:9", 4],
    ["nothing plays any more", "tidal:1", null],
  ])("takes nothing out when %s", async (_, next, currentIndex) => {
    const { actions, queueRemove } = setup(next, currentIndex);
    await actions.playNext([row(1)]);
    await actions.runToast();
    expect(queueRemove).not.toHaveBeenCalled();
    expect(actions.toast).toBe("That track is no longer next");
  });

  it("has nothing to press for a whole album", async () => {
    const { actions } = setup("tidal:1");
    await actions.playNext([row(1), row(2)]);
    expect([actions.toast, actions.toastKey]).toEqual(["2 tracks play next", null]);
  });
});
