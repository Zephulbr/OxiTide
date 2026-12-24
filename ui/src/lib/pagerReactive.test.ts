// @vitest-environment jsdom
// The browser build of Svelte: in the node tests (`pager.test.ts`) nothing is reactive.
import { flushSync } from "svelte";
import { toStore } from "svelte/store";
import { expect, it, vi } from "vitest";
import type { Track, TrackPage } from "./api";
import { createTrackPager } from "./pager.svelte";
import { trackRows } from "./rows";

const album = { id: 7, title: "Album", cover: null };
const track = (id: number): Track => ({
  id,
  title: `T${id}`,
  duration: 1,
  artists: [{ id: 70 + id, name: `A${id}` }],
  album,
  trackNumber: 1,
  volumeNumber: 1,
  explicit: false,
});

function twoPages() {
  const given = [track(1), track(2), track(3), track(4)];
  const load = vi.fn(
    async (offset: number, limit: number): Promise<TrackPage> => ({
      items: given.slice(offset, offset + limit),
      offset,
      limit,
      total: given.length,
    }),
  );
  return { given, load };
}

it("tells its readers about every change of the list", async () => {
  const { load } = twoPages();
  const pager = createTrackPager("reactive-list", load, { pageSize: 2, prefetch: false });
  const seen: number[][] = [];
  const stop = toStore(() => pager.items.map((t) => t.id)).subscribe((ids) => seen.push(ids));
  await pager.loadMore();
  flushSync();
  await pager.loadMore();
  flushSync();
  pager.moveItem(0, 3);
  flushSync();
  pager.removeItem(3);
  flushSync();
  stop();

  expect(seen).toEqual([[], [1, 2], [1, 2, 3, 4], [2, 3, 4, 1], [2, 4, 1]]);
});

// The Tracks page reads every loaded track to make its rows. With a deep `$state` list that made
// a proxy of each track, album and artist (about 7,000 for 1,000 tracks), and the page's memory
// grew by far more than the proxies (2026-12-24).
it("hands out the tracks themselves, and reading them all makes no copies", async () => {
  const { given, load } = twoPages();
  const pager = createTrackPager("plain-list", load, { pageSize: 4, prefetch: false });
  await pager.loadMore();
  trackRows(pager.items);

  expect(pager.items[0]).toBe(given[0]);
  expect(pager.items[3].album).toBe(album);
  expect(pager.items[3].artists[0]).toBe(given[3].artists[0]);
});
