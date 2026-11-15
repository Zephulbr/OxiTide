import { describe, expect, it, vi } from "vitest";
import { t } from "./i18n.svelte";
import { isLibraryRef, libraryErrorMessage, memoizedBy, playableFrom } from "./localLibrary";
import type { TrackRow } from "./rows";

describe("memoized conversion", () => {
  it("converts each input once and returns the same result for it", () => {
    const convert = vi.fn((item: { n: number }) => ({ doubled: item.n * 2 }));
    const cached = memoizedBy(convert);
    const first = { n: 1 };
    const a = cached(first);
    expect(cached(first)).toBe(a);
    expect(a).toEqual({ doubled: 2 });
    expect(convert).toHaveBeenCalledTimes(1);
    cached({ n: 1 });
    expect(convert).toHaveBeenCalledTimes(2);
  });
});

function row(id: number, available = true): TrackRow {
  return {
    track: `local:t${id}`,
    title: `T${id}`,
    artist: "A",
    duration_secs: 1,
    available,
  };
}

describe("library refs", () => {
  it("treats every ref but TIDAL's as a library ref", () => {
    expect(isLibraryRef("local:b1a2")).toBe(true);
    expect(isLibraryRef("tidal:56")).toBe(false);
  });
});

describe("library errors", () => {
  it("translates the two errors a user can act on", () => {
    expect(libraryErrorMessage("the library is still opening")).toBe(t("local.error.opening"));
    expect(libraryErrorMessage("the local library is still opening")).toBe(t("local.error.opening"));
    expect(libraryErrorMessage("no local album b1")).toBe(t("local.error.notFound"));
    expect(libraryErrorMessage("not a local folder")).toBe(t("local.error.notFound"));
    expect(libraryErrorMessage("that folder is no longer a library root")).toBe(t("local.error.notFound"));
  });

  it("shows any other message as it came", () => {
    expect(libraryErrorMessage("disk I/O error")).toBe("disk I/O error");
  });
});

describe("playable tracks", () => {
  it("drops unavailable rows and starts at the first playable row from the index", () => {
    const rows = [row(1), row(2, false), row(3), row(4, false), row(5)];
    const from = playableFrom(rows, 1);
    expect(from.rows.map((r) => r.title)).toEqual(["T1", "T3", "T5"]);
    expect(from.start).toBe(1);
  });

  it("plays all from the first playable row when the index is 0", () => {
    const rows = [row(1, false), row(2)];
    expect(playableFrom(rows, 0)).toEqual({ rows: [rows[1]], start: 0 });
  });

  it("starts at 0 when nothing at or after the index can play", () => {
    const rows = [row(1), row(2, false)];
    expect(playableFrom(rows, 1)).toEqual({ rows: [rows[0]], start: 0 });
  });
});
