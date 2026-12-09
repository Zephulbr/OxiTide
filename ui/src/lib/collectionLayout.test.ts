import { describe, expect, it } from "vitest";
import { COLLECTION_KEYS, normalizeLayout } from "./collectionLayout.svelte";

/// The old My Collection layout is read once, for its migration into TIDAL's sidebar pages
/// (`sidebarLayout.test.ts` covers the migration itself).
describe("the old collection layout reader", () => {
  it("defaults to the old split: four shown, three under Show more", () => {
    const prefs = normalizeLayout(undefined);
    expect(prefs.order).toEqual([...COLLECTION_KEYS]);
    expect(prefs.split).toBe(4);
    expect(prefs.open).toBe(false);
  });

  it("drops unknown and repeated keys and appends missing ones below the line", () => {
    const prefs = normalizeLayout({
      order: ["tracks", "bogus", "tracks", "albums"],
      split: 5,
      open: true,
    });
    expect(prefs.order.slice(0, 2)).toEqual(["tracks", "albums"]);
    expect(new Set(prefs.order)).toEqual(new Set(COLLECTION_KEYS));
    expect(prefs.order).toHaveLength(COLLECTION_KEYS.length);
    // The split is clamped to the saved keys, so the new ones start hidden.
    expect(prefs.split).toBe(2);
    expect(prefs.open).toBe(true);
  });

  it("accepts all-hidden and all-shown splits", () => {
    expect(normalizeLayout({ order: [...COLLECTION_KEYS], split: 0 }).split).toBe(0);
    expect(normalizeLayout({ order: [...COLLECTION_KEYS], split: 7 }).split).toBe(7);
    expect(normalizeLayout({ order: [...COLLECTION_KEYS], split: -3 }).split).toBe(0);
    expect(normalizeLayout({ order: [...COLLECTION_KEYS], split: 1.5 }).split).toBe(4);
  });
});
