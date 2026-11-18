import { describe, expect, it, vi } from "vitest";
import { t } from "./i18n.svelte";
import {
  LOCAL_SETUP_ROUTE,
  LOCAL_SETUP_ROW,
  isLibraryRef,
  libraryErrorMessage,
  memoizedBy,
  openLocalSetup,
  playableFrom,
} from "./localLibrary";
import type { Nav } from "./nav.svelte";
import { settingsJump } from "./settingsJump.svelte";
import type { TrackRow } from "./rows";

describe("set up Local", () => {
  // The route is plain Settings (no history entry for a target, nothing persisted); the
  // one-shot request carries the folders row, so a second click lands there again.
  it("asks Settings for the folders row and goes to Settings", () => {
    const goto = vi.fn();
    openLocalSetup({ goto } as unknown as Nav);
    expect(settingsJump.pending).toBe(LOCAL_SETUP_ROW);
    expect(goto).toHaveBeenCalledWith(LOCAL_SETUP_ROUTE);
    expect(LOCAL_SETUP_ROUTE).toEqual({ name: "settings" });
    settingsJump.take();
  });

  it("asks again on a second click while Settings is already open", () => {
    const goto = vi.fn();
    openLocalSetup({ goto } as unknown as Nav);
    expect(settingsJump.take()).toBe(LOCAL_SETUP_ROW);
    openLocalSetup({ goto } as unknown as Nav);
    expect(settingsJump.take()).toBe(LOCAL_SETUP_ROW);
    expect(goto).toHaveBeenCalledTimes(2);
  });
});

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
