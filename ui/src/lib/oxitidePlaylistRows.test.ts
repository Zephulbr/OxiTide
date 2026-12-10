import { beforeEach, describe, expect, it, vi } from "vitest";
import type { OxitidePlaylistEntry, TrackSummary } from "./api";

const getTrackSummaries = vi.fn();
const oxitidePlaylist = vi.fn();
vi.mock("./api", () => ({
  api: {
    getTrackSummaries: (refs: string[]) => getTrackSummaries(refs),
    oxitidePlaylist: (id: string, page: unknown) => oxitidePlaylist(id, page),
  },
}));

import { availabilityOf, entryRow, loadPlaylistItems, loadPlaylistRows, planMoves } from "./oxitidePlaylistRows";

function entry(position: number, track: string, title = `Title ${position}`): OxitidePlaylistEntry {
  return {
    position,
    track: track as OxitidePlaylistEntry["track"],
    snapshot: {
      track_id: track as OxitidePlaylistEntry["track"],
      title,
      artist: "Artist A, Artist B",
      album: "Album",
      duration_secs: 200,
      cover: "tidal:cover",
      artist_refs: [{ ref: "tidal:1", name: "Artist A" }],
      album_id: "tidal:9",
    },
    added_at: Date.UTC(2026, 10, 20),
  };
}

function summary(track: string, available: boolean): TrackSummary {
  return { track: track as TrackSummary["track"], title: "x", artist: "y", duration_secs: 1, available };
}

beforeEach(() => {
  getTrackSummaries.mockReset();
  oxitidePlaylist.mockReset();
});

describe("a playlist entry as a row", () => {
  it("comes from the snapshot, with the add date, and counts as available until a source says otherwise", () => {
    const row = entryRow(entry(0, "tidal:5", "Song"));
    expect(row).toMatchObject({
      track: "tidal:5",
      title: "Song",
      artist: "Artist A, Artist B",
      album: "Album",
      album_ref: "tidal:9",
      art: "tidal:cover",
      available: true,
      added: "2026-11-20T00:00:00.000Z",
    });
    expect(row.artists).toEqual([{ ref: "tidal:1", name: "Artist A" }]);
    expect(entryRow(entry(0, "tidal:5"), { available: false }).available).toBe(false);
  });
});

describe("asking the sources about a page", () => {
  const ready = () => "ready" as const;

  it("asks each source on its own, so one source failing leaves the others' answers", async () => {
    getTrackSummaries.mockImplementation(async (refs: string[]) => {
      if (refs[0].startsWith("tidal:")) throw new Error("signed out");
      return refs.map((ref) => summary(ref, true));
    });
    const answers = await availabilityOf(["tidal:1", "local:a", "local:b", "local:a"], ready);
    expect(getTrackSummaries).toHaveBeenCalledTimes(2);
    expect(answers.has("tidal:1")).toBe(false);
    expect(answers.get("local:a")?.available).toBe(true);
    expect(answers.get("local:b")?.available).toBe(true);
  });

  it("marks a track its source no longer resolves, and one whose drive is away, as unavailable", async () => {
    getTrackSummaries.mockResolvedValue([null, summary("local:away", false), summary("local:ok", true)]);
    const answers = await availabilityOf(["local:gone", "local:away", "local:ok"], ready);
    expect([...answers].map(([ref, facts]) => [ref, facts.available])).toEqual([
      ["local:gone", false],
      ["local:away", false],
      ["local:ok", true],
    ]);
  });

  it("marks a disabled source's tracks unavailable without asking it", async () => {
    const answers = await availabilityOf(["local:a", "tidal:1"], (source) => (source === "local" ? "disabled" : "ready"));
    expect(answers.get("local:a")?.available).toBe(false);
    expect(getTrackSummaries).toHaveBeenCalledTimes(1);
    expect(getTrackSummaries).toHaveBeenCalledWith(["tidal:1"]);
  });

  it("brings a file's format and a stream's tier for the quality badge (UP-D3)", async () => {
    const format = { codec: "flac", sample_rate: 96_000, bit_depth: 24, channels: 2, bitrate_kbps: null };
    getTrackSummaries.mockImplementation(async (refs: string[]) =>
      refs.map((ref) =>
        ref.startsWith("local:") ? { ...summary(ref, true), format } : { ...summary(ref, true), quality: "max" },
      ),
    );
    const answers = await availabilityOf(["local:a", "tidal:1"], ready);
    expect(answers.get("local:a")).toEqual({ available: true, format, quality: undefined });
    expect(answers.get("tidal:1")).toEqual({ available: true, format: undefined, quality: "max" });
    const row = entryRow(entry(0, "tidal:1"), answers.get("tidal:1"));
    expect(row.quality).toBe("max");
  });

  it("does not ask a source that cannot answer, such as a signed-out TIDAL", async () => {
    const answers = await availabilityOf(["tidal:1"], () => "signed_out");
    expect(getTrackSummaries).not.toHaveBeenCalled();
    expect(answers.size).toBe(0);
  });

  it("asks a source the list does not know, and one that is offline", async () => {
    getTrackSummaries.mockImplementation(async (refs: string[]) => refs.map(() => null));
    const answers = await availabilityOf(["jellyfin:x", "tidal:2"], (source) => (source === "tidal" ? "offline" : undefined));
    expect(getTrackSummaries).toHaveBeenCalledTimes(2);
    expect(answers.get("jellyfin:x")?.available).toBe(false);
  });
});

describe("loading a page", () => {
  it("answers with the entries as soon as the library does, without asking any source", async () => {
    oxitidePlaylist.mockResolvedValue({
      playlist: { id: "oxitide:p" },
      entries: { items: [entry(0, "local:a"), entry(1, "tidal:2")], total: 2 },
    });
    getTrackSummaries.mockReturnValue(new Promise(() => {}));
    const page = await loadPlaylistItems("oxitide:p", 0, 200);
    expect(page.total).toBe(2);
    expect(page.items.map((item) => item.track)).toEqual(["local:a", "tidal:2"]);
    expect(getTrackSummaries).not.toHaveBeenCalled();
  });

  it("reads every page of a playlist for a drop that takes it whole", async () => {
    oxitidePlaylist
      .mockResolvedValueOnce({ playlist: {}, entries: { items: [entry(0, "tidal:1"), entry(1, "tidal:2")], total: 3 } })
      .mockResolvedValueOnce({ playlist: {}, entries: { items: [entry(2, "tidal:3")], total: 3 } });
    const rows = await loadPlaylistRows("oxitide:p");
    expect(rows.map((row) => row.track)).toEqual(["tidal:1", "tidal:2", "tidal:3"]);
    expect(oxitidePlaylist).toHaveBeenNthCalledWith(2, "oxitide:p", { offset: 2, limit: 200 });
  });
});
/// Applies the backend's move (puts the entry at `to`, the ones between shift by one).
function apply(order: string[], step: { from: number; to: number }): string[] {
  const next = [...order];
  const [moved] = next.splice(step.from, 1);
  next.splice(step.to, 0, moved);
  return next;
}

/// What a drop of `from` before the gap `slot` should leave: the others in order, the
/// dragged rows together in their own order where the gap was.
function expected(order: string[], from: number[], slot: number): string[] {
  const picked = [...from].sort((a, b) => a - b);
  const moved = picked.map((at) => order[at]);
  const rest = order.filter((_, at) => !picked.includes(at));
  const before = order.slice(0, slot).filter((_, at) => !picked.includes(at)).length;
  return [...rest.slice(0, before), ...moved, ...rest.slice(before)];
}

describe("planning a multi-row reorder", () => {
  const order = ["a", "b", "c", "d", "e", "f", "g"];

  it("ends where a one-row drop would, step by step, for every selection and slot", () => {
    for (let mask = 1; mask < 1 << order.length; mask++) {
      const from = order.map((_, at) => at).filter((at) => (mask & (1 << at)) !== 0);
      for (let slot = 0; slot <= order.length; slot++) {
        let now = order;
        for (const step of planMoves(order.length, from, slot)) now = apply(now, step);
        expect(now, `from ${from} to slot ${slot}`).toEqual(expected(order, from, slot));
      }
    }
  });

  it("makes one move for a row dragged down by one gap and none for a row left in place", () => {
    expect(planMoves(7, [2], 4)).toEqual([{ from: 2, to: 3 }]);
    expect(planMoves(7, [2], 3)).toEqual([]);
    expect(planMoves(7, [2], 2)).toEqual([]);
  });

  it("ignores positions outside the playlist and repeats", () => {
    expect(planMoves(3, [1, 1, 9, -1], 0)).toEqual([{ from: 1, to: 0 }]);
  });
});
