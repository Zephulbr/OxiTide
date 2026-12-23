import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { SearchHits } from "./api";
import { createSourceSearch } from "./sourceSearch.svelte";

const none = (): SearchHits => ({ tracks: [], albums: [], artists: [], genres: [] });
const one = (name: string): SearchHits => ({
  tracks: [],
  albums: [],
  artists: [{ artist: `local:${name}`, name }],
  genres: [],
});

type Fetch = (source: string, query: string) => Promise<SearchHits>;

function setup(sources: string[], fetch: Fetch, cached: Record<string, SearchHits> = {}) {
  const calls: string[] = [];
  const search = createSourceSearch({
    fetch(source, query) {
      calls.push(`${source}:${query}`);
      return fetch(source, query);
    },
    peek: (source, query) => cached[`${source}:${query}`],
    sources: () => sources,
  });
  return { search, calls };
}

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

describe("createSourceSearch", () => {
  it("asks every source once after the debounce, with the trimmed query", async () => {
    const { search, calls } = setup(["local", "other"], async (_, query) => one(query));
    search.setQuery(" abc ");
    expect(calls).toEqual([]);
    await vi.advanceTimersByTimeAsync(300);
    expect(calls).toEqual(["local:abc", "other:abc"]);
    expect(search.answered).toBe("abc");
    expect(search.answer("local")?.status).toBe("ready");
  });

  it("fails one source alone: the others keep their answers", async () => {
    const { search } = setup(["local", "other"], async (source, query) => {
      if (source === "local") throw "still opening";
      return one(query);
    });
    search.setQuery("abc");
    await vi.advanceTimersByTimeAsync(300);
    expect(search.answer("local")).toMatchObject({ status: "failed", error: "still opening", hits: null });
    expect(search.answer("other")?.status).toBe("ready");
  });

  it("shows the answers that have landed while a slow source is still asked", async () => {
    const { search } = setup(["slow", "fast"], (source, query) =>
      source === "fast" ? Promise.resolve(one(query)) : new Promise<SearchHits>(() => {}),
    );
    search.setQuery("abc");
    await vi.advanceTimersByTimeAsync(300);
    expect(search.answer("fast")?.status).toBe("ready");
    expect(search.answer("slow")?.status).toBe("loading");
  });

  it("drops an answer for a query the user has moved past", async () => {
    const pending: (() => void)[] = [];
    const { search } = setup(["local"], (_, query) => new Promise<SearchHits>((resolve) => pending.push(() => resolve(one(query)))));
    search.setQuery("abc");
    await vi.advanceTimersByTimeAsync(300);
    search.setQuery("abcd");
    pending[0]();
    await vi.advanceTimersByTimeAsync(0);
    expect(search.answer("local")?.status).toBe("loading");
    await vi.advanceTimersByTimeAsync(300);
    pending[1]();
    await vi.advanceTimersByTimeAsync(0);
    expect(search.answer("local")).toMatchObject({ query: "abcd", status: "ready" });
  });

  it("keeps the previous hits on screen while a newer query loads", async () => {
    const { search } = setup(["local"], (_, query) => (query === "abc" ? Promise.resolve(one("abc")) : new Promise<SearchHits>(() => {})));
    search.setQuery("abc");
    await vi.advanceTimersByTimeAsync(300);
    search.setQuery("abcd");
    await vi.advanceTimersByTimeAsync(300);
    expect(search.answer("local")).toMatchObject({ query: "abcd", status: "loading", hits: one("abc") });
  });

  it("clears under two characters, and asks at once on Enter from one", async () => {
    const { search, calls } = setup(["local"], async (_, query) => one(query));
    search.setQuery("ab");
    await vi.advanceTimersByTimeAsync(300);
    search.setQuery("a");
    expect(search.answered).toBe("");
    expect(search.answer("local")).toBeUndefined();
    search.setQuery("x");
    search.runNow();
    await vi.advanceTimersByTimeAsync(0);
    expect(calls).toEqual(["local:ab", "local:x"]);
  });

  it("shows cached answers at once on restore and asks only the rest", async () => {
    const cached = { "local:abc": one("cached") };
    const { search, calls } = setup(["local", "other"], async (_, query) => one(query), cached);
    search.restore("abc");
    expect(search.answered).toBe("abc");
    expect(search.answer("local")).toMatchObject({ status: "ready", hits: cached["local:abc"] });
    expect(search.answer("other")?.status).toBe("loading");
    await vi.advanceTimersByTimeAsync(0);
    expect(calls).toEqual(["other:abc"]);
    expect(search.answer("other")?.status).toBe("ready");
  });

  it("retries one source whatever it answered, and refreshes only one with no answer or a failed one", async () => {
    let down = true;
    const { search, calls } = setup(["local", "other"], async (source, query) => {
      if (source === "local" && down) throw "down";
      return one(query);
    });
    search.setQuery("abc");
    await vi.advanceTimersByTimeAsync(300);
    expect(search.answer("local")?.status).toBe("failed");
    down = false;
    search.refresh("other");
    search.refresh("local");
    search.retry("other");
    await vi.advanceTimersByTimeAsync(0);
    expect(calls).toEqual(["local:abc", "other:abc", "local:abc", "other:abc"]);
    expect(search.answer("local")?.status).toBe("ready");
  });

  it("asks nothing for a source the query did not name", async () => {
    const { search, calls } = setup([], async () => none());
    search.setQuery("abc");
    await vi.advanceTimersByTimeAsync(300);
    expect(calls).toEqual([]);
    expect(search.answered).toBe("abc");
  });

  it("drops a pending run when disposed, and an answer still in flight never lands", async () => {
    const pending: (() => void)[] = [];
    const { search, calls } = setup(["local"], (_, query) => new Promise<SearchHits>((resolve) => pending.push(() => resolve(one(query)))));
    search.setQuery("ab");
    search.dispose();
    await vi.advanceTimersByTimeAsync(300);
    expect(calls).toEqual([]);

    search.setQuery("abc");
    await vi.advanceTimersByTimeAsync(300);
    expect(calls).toEqual(["local:abc"]);
    search.dispose();
    pending[0]();
    await vi.advanceTimersByTimeAsync(0);
    expect(search.answer("local")).toBeUndefined();
  });

  it("forgets the text and its answers on reset", async () => {
    const { search } = setup(["local"], async (_, query) => one(query));
    search.setQuery("abc");
    await vi.advanceTimersByTimeAsync(300);
    search.reset();
    expect(search.query).toBe("");
    expect(search.answered).toBe("");
    expect(search.answer("local")).toBeUndefined();
  });
});
