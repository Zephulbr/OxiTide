import { describe, expect, it, vi } from "vitest";
import type { Paged } from "./api";
import { createPagedList, LIBRARY_BULK, LIBRARY_PAGE } from "./libraryPager.svelte";

/// A library of `total` numbered rows that answers each request with at most
/// `serverLimit` of them, as the command clamps a page's limit.
function library(total: number, serverLimit = LIBRARY_BULK) {
  const fetch = vi.fn(async (offset: number, limit: number): Promise<Paged<number>> => {
    const take = Math.min(limit, serverLimit, Math.max(0, total - offset));
    return { items: Array.from({ length: take }, (_, i) => offset + i), total };
  });
  return { fetch };
}

describe("the paged list", () => {
  it("loads the first page from offset 0 and advances by the rows that came back", async () => {
    const { fetch } = library(450, 100);
    const list = createPagedList(fetch, 200);
    await list.loadMore();
    expect(fetch).toHaveBeenLastCalledWith(0, 200);
    expect(list.items).toHaveLength(100);
    expect(list.done).toBe(false);

    await list.loadMore();
    expect(fetch).toHaveBeenLastCalledWith(100, 200);
    expect(list.items).toHaveLength(200);
    expect(list.total).toBe(450);
  });

  it("loads every remaining page for ensureAll, then reports done", async () => {
    const { fetch } = library(1000);
    const list = createPagedList(fetch);
    await list.ensureAll();
    expect(list.items).toHaveLength(1000);
    expect(list.done).toBe(true);
    expect(fetch).toHaveBeenCalledTimes(5);
    expect(list.items[999]).toBe(999);
  });

  it("opens with a small page and loads the rest in large ones when asked to", async () => {
    const { fetch } = library(5000);
    const list = createPagedList(fetch, LIBRARY_PAGE, LIBRARY_BULK);
    await list.loadMore();
    await list.ensureAll();
    expect(fetch.mock.calls).toEqual([
      [0, LIBRARY_PAGE],
      [200, LIBRARY_BULK],
      [2200, LIBRARY_BULK],
      [4200, LIBRARY_BULK],
    ]);
    expect(list.items).toEqual(Array.from({ length: 5000 }, (_, i) => i));
    expect(list.done).toBe(true);
  });

  it("takes shorter pages than it asked for, without a gap", async () => {
    const { fetch } = library(1000, 300);
    const list = createPagedList(fetch, LIBRARY_PAGE, LIBRARY_BULK);
    await list.ensureAll();
    expect(list.items).toEqual(Array.from({ length: 1000 }, (_, i) => i));
    expect(fetch).toHaveBeenCalledTimes(4);
  });

  it("waits for the page on its way before it loads the rest", async () => {
    const { fetch } = library(1000);
    const list = createPagedList(fetch, LIBRARY_PAGE, LIBRARY_BULK);
    const scrolled = list.loadMore();
    await Promise.all([scrolled, list.ensureAll()]);
    expect(fetch.mock.calls).toEqual([[0, LIBRARY_PAGE], [200, LIBRARY_BULK]]);
    expect(list.items).toEqual(Array.from({ length: 1000 }, (_, i) => i));
  });

  it("ends the list on an empty page even when the total claims more rows", async () => {
    const fetch = vi.fn(async (offset: number): Promise<Paged<number>> => ({
      items: offset === 0 ? [1, 2] : [],
      total: 50,
    }));
    const list = createPagedList(fetch, 2);
    await list.ensureAll();
    expect(list.items).toEqual([1, 2]);
    expect(list.done).toBe(true);
    expect(fetch).toHaveBeenCalledTimes(2);
  });

  it("keeps the failure in error, and a second load retries from where it stopped", async () => {
    let fail = true;
    const fetch = vi.fn(async (offset: number): Promise<Paged<number>> => {
      if (fail) throw "the library is still opening";
      return { items: [offset], total: 1 };
    });
    const list = createPagedList(fetch);
    await list.loadMore();
    expect(list.error).toBe("the library is still opening");
    expect(list.items).toEqual([]);

    fail = false;
    await list.loadMore();
    expect(list.error).toBe("");
    expect(list.items).toEqual([0]);
  });

  it("shares one request while a page is in flight", async () => {
    const { fetch } = library(10);
    const list = createPagedList(fetch);
    await Promise.all([list.loadMore(), list.loadMore()]);
    expect(fetch).toHaveBeenCalledTimes(1);
  });

  it("drops a page that lands after a reset, and starts over from the first row", async () => {
    let release: (value: Paged<number>) => void = () => {};
    const fetch = vi
      .fn<(offset: number, limit: number) => Promise<Paged<number>>>()
      .mockImplementationOnce(() => new Promise((resolve) => (release = resolve)))
      .mockResolvedValueOnce({ items: [7], total: 1 });
    const list = createPagedList(fetch);
    const stale = list.loadMore();
    list.reset();
    await list.loadMore();
    release({ items: [1, 2, 3], total: 3 });
    await stale;
    expect(list.items).toEqual([7]);
    expect(list.total).toBe(1);
  });

  it("is done for an empty result after its first page", async () => {
    const list = createPagedList(async () => ({ items: [], total: 0 }));
    await list.loadMore();
    expect(list.done).toBe(true);
    expect(list.items).toEqual([]);
  });
});
