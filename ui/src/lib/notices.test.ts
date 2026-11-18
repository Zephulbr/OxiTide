import { describe, expect, it } from "vitest";
import type { NoticesDto } from "./api";
import { noticeViews, type NoticeId } from "./notices";
import { createNoticeDismissals } from "./noticeDismissals.svelte";

const none: NoticesDto = { library: null, local_db: null, tidal_signed_out: false };
const identity = (value: string) => value;
const formatted = (value: string) => `at ${value}`;
const nothing = new Set<NoticeId>();

describe("the notice items", () => {
  it("has nothing to show when nothing is wrong", () => {
    expect(noticeViews(none, nothing, identity)).toEqual([]);
  });

  it("warns about a library written by a newer build, with Settings to look at", () => {
    const views = noticeViews(
      { ...none, library: { kind: "newer", found: 9, supported: 4 } },
      nothing,
      identity,
    );
    expect(views).toEqual([
      {
        id: "library",
        tone: "warning",
        key: "notices.libraryNewer",
        params: {},
        persistent: true,
        settings: true,
        tidal: false,
      },
    ]);
  });

  it("says when the library was restored, through the time formatter", () => {
    const [view] = noticeViews(
      { ...none, library: { kind: "restored", reason: "startup", backup_at: "2026-11-10T08:30:00Z", set: "s" } },
      nothing,
      formatted,
    );
    expect(view).toMatchObject({
      id: "library",
      tone: "info",
      key: "notices.libraryRestored",
      params: { when: "at 2026-11-10T08:30:00Z" },
      persistent: true,
    });
  });

  it("warns about a lost library and about one that failed to open, with its message", () => {
    const [lost] = noticeViews({ ...none, library: { kind: "lost", reason: "corrupt" } }, nothing, identity);
    expect(lost).toMatchObject({ tone: "warning", key: "notices.libraryLost", params: {} });

    const [failed] = noticeViews(
      { ...none, library: { kind: "failed", message: "disk full" } },
      nothing,
      identity,
    );
    expect(failed).toMatchObject({
      tone: "warning",
      key: "notices.libraryFailed",
      params: { message: "disk full" },
    });
  });

  it("reports a rebuilt local index for this session only, with no actions", () => {
    const [view] = noticeViews(
      { ...none, local_db: { kind: "rebuilt_corrupt", reason: "bad header" } },
      nothing,
      identity,
    );
    expect(view).toEqual({
      id: "local-db",
      tone: "info",
      key: "notices.localDbRebuilt",
      params: {},
      persistent: false,
      settings: false,
      tidal: false,
    });
  });

  it("reminds on every start that TIDAL is signed out, with Sign in and Disable TIDAL", () => {
    const [view] = noticeViews({ ...none, tidal_signed_out: true }, nothing, identity);
    expect(view).toEqual({
      id: "tidal",
      tone: "info",
      key: "notices.tidalSignedOut",
      params: {},
      persistent: false,
      settings: false,
      tidal: true,
    });
  });

  it("lists the kinds in the order library, local index, TIDAL", () => {
    const views = noticeViews(
      {
        library: { kind: "lost", reason: "x" },
        local_db: { kind: "rebuilt_newer", found: 3, supported: 2 },
        tidal_signed_out: true,
      },
      nothing,
      identity,
    );
    expect(views.map((view) => view.id)).toEqual(["library", "local-db", "tidal"]);
  });

  it("hides a dismissed kind and only that kind", () => {
    const everything: NoticesDto = {
      library: { kind: "lost", reason: "x" },
      local_db: { kind: "rebuilt_newer", found: 3, supported: 2 },
      tidal_signed_out: true,
    };
    expect(noticeViews(everything, new Set<NoticeId>(["library"]), identity).map((v) => v.id)).toEqual([
      "local-db",
      "tidal",
    ]);
    expect(noticeViews(everything, new Set<NoticeId>(["tidal", "local-db"]), identity).map((v) => v.id)).toEqual([
      "library",
    ]);
  });
});

describe("the session's dismissals", () => {
  it("keeps each dismissed notice once", () => {
    const dismissals = createNoticeDismissals();
    expect(dismissals.ids.size).toBe(0);
    dismissals.dismiss("tidal");
    dismissals.dismiss("tidal");
    dismissals.dismiss("local-db");
    expect([...dismissals.ids].sort()).toEqual(["local-db", "tidal"]);
  });
});
