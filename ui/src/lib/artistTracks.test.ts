import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Track } from "./api";

vi.mock("./api", () => ({
  api: {
    getArtistTopTracksPage: vi.fn(),
    playTracks: vi.fn(async () => 41),
    queueExtendContext: vi.fn(async () => true),
  },
}));
vi.mock("./trackFlags.svelte", () => ({
  trackFlags: {
    filterPlayable: vi.fn(async (items: TrackRow[], start: number) => ({ items, start })),
    filterQueued: vi.fn(async (items: TrackRow[]) => items),
  },
}));
vi.mock("./playSource.svelte", () => {
  const source = {
    from: null as unknown,
    set: vi.fn((from: unknown) => {
      source.from = from;
    }),
  };
  return { playSource: source };
});

import { api, type TrackPage } from "./api";
import { FIRST_PAGE, artistTracksPager, firstThenArtist, playArtistTracks } from "./artistTracks";
import { clearPagerCache } from "./pager.svelte";
import { playSource } from "./playSource.svelte";
import { trackRowFromTidal, type TrackRow } from "./rows";

const track = (id: number): Track => ({
  id,
  title: `T${id}`,
  duration: 1,
  artists: [{ id: 7, name: "Band" }],
  trackNumber: 1,
  volumeNumber: 1,
  explicit: false,
});

/// The search row a track becomes, as the results list shows it.
const row = (id: number): TrackRow => trackRowFromTidal(track(id));
const idOf = (r: TrackRow) => Number(r.track.slice("tidal:".length));

beforeEach(() => {
  vi.clearAllMocks();
  clearPagerCache();
});

describe("firstThenArtist", () => {
  it("puts the picked track first without repeating it", () => {
    const all = [row(1), row(2), row(3)];
    expect(firstThenArtist(row(2), all).map(idOf)).toEqual([2, 1, 3]);
  });

  it("keeps a picked track the artist list lacks", () => {
    expect(firstThenArtist(row(9), [row(1)]).map(idOf)).toEqual([9, 1]);
  });

  it("is the artist list without a pick", () => {
    expect(firstThenArtist(undefined, [row(1), row(2)]).map(idOf)).toEqual([1, 2]);
  });
});

const BAND = { id: 7, name: "Band" };
const FROM = { kind: "artist", name: "Band", route: { name: "artist", id: "tidal:7" } };

/// A server holding `count` tracks with ids 1..count, served in windows.
function serve(count: number) {
  vi.mocked(api.getArtistTopTracksPage).mockImplementation(async (_id, offset, limit) => {
    const ids = Array.from({ length: Math.max(0, Math.min(limit, count - offset)) }, (_, i) => offset + i + 1);
    return { items: ids.map(track), total: count, offset, limit } satisfies TrackPage;
  });
}

const queued = (call: unknown[]) =>
  (call[0] as { track_id: string }[]).map((item) => Number(item.track_id.slice("tidal:".length)));

describe("playArtistTracks (issue #3)", () => {
  it("plays a small artist's whole list at once", async () => {
    serve(3);

    expect(await playArtistTracks(BAND, row(3))).toBe(true);

    expect(api.getArtistTopTracksPage).toHaveBeenCalledTimes(1);
    expect(api.getArtistTopTracksPage).toHaveBeenCalledWith(7, 0, FIRST_PAGE);
    expect(queued(vi.mocked(api.playTracks).mock.calls[0])).toEqual([3, 1, 2]);
    expect(api.queueExtendContext).not.toHaveBeenCalled();
    expect(playSource.set).toHaveBeenCalledWith(FROM, ["tidal:3", "tidal:1", "tidal:2"]);
  });

  it("starts on the first page, then adds the rest to the play's context", async () => {
    serve(250);

    await playArtistTracks(BAND, row(180));

    const head = queued(vi.mocked(api.playTracks).mock.calls[0]);
    expect(head[0]).toBe(180);
    expect(head).toHaveLength(FIRST_PAGE + 1);
    await vi.waitFor(() => expect(api.queueExtendContext).toHaveBeenCalled());
    const [items, context] = vi.mocked(api.queueExtendContext).mock.calls[0];
    expect(context).toBe(41);
    const rest = queued([items]);
    expect(rest).not.toContain(180);
    expect(new Set([...head, ...rest]).size).toBe(250);
    expect(head.length + rest.length).toBe(250);
    await vi.waitFor(() =>
      expect(vi.mocked(playSource.set).mock.lastCall?.[1]).toHaveLength(250),
    );
  });

  it("plays a cached list whole without fetching", async () => {
    serve(250);
    await artistTracksPager(7).ensureAll();
    vi.mocked(api.getArtistTopTracksPage).mockClear();

    await playArtistTracks(BAND, row(5));

    expect(api.getArtistTopTracksPage).not.toHaveBeenCalled();
    expect(queued(vi.mocked(api.playTracks).mock.calls[0])).toHaveLength(250);
    expect(api.queueExtendContext).not.toHaveBeenCalled();
  });

  it("throws when the first page fails to load", async () => {
    vi.mocked(api.getArtistTopTracksPage).mockRejectedValue(new Error("offline"));
    await expect(playArtistTracks(BAND, row(3))).rejects.toThrow("offline");
    expect(api.playTracks).not.toHaveBeenCalled();
  });
});
