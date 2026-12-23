import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BackupSetDto, EarlierDataDto, RestorePlanDto, RestoreRollback } from "./api";
import {
  choiceOf,
  dayText,
  earlierLine,
  lastBackupText,
  lockText,
  nameList,
  partRows,
  relativeWhen,
  rollbackItems,
  rollbackSentences,
  sentence,
  setLine,
  whenText,
} from "./backups";
import { systemClock } from "./clock.svelte";

const now = new Date(2026, 11, 18, 20, 0);
const at = (month: number, day: number, hour = 12, minute = 0, year = 2026) =>
  new Date(year, month - 1, day, hour, minute).toISOString();
const plain = (text: string) => text.replace(/\s/g, " ");

beforeEach(() => {
  vi.spyOn(systemClock, "choice", "get").mockReturnValue("h24");
});
afterEach(() => {
  vi.restoreAllMocks();
});

function set(over: Partial<BackupSetDto> = {}): BackupSetDto {
  return {
    name: "20261215T221600Z-daily",
    reason: "daily",
    subject: null,
    created_at: at(12, 15, 23, 16),
    app_version: "2.0.0",
    counts: { favorites: 0, playlists: 1, playlist_entries: 5 },
    plays: 1284,
    bytes: 0.8 * 1024 * 1024,
    readable: true,
    problem: null,
    lock: null,
    after_problem: false,
    ...over,
  };
}

describe("when a backup was made", () => {
  it("is relative by the calendar, then a date, with the year only when it is another", () => {
    expect(relativeWhen(at(12, 18, 0, 5), now)).toBe("Today, 00:05");
    expect(relativeWhen(at(12, 17, 23, 50), new Date(2026, 11, 18, 0, 10))).toBe("Yesterday, 23:50");
    expect(plain(relativeWhen(at(12, 15, 23, 16), now))).toBe("Dec 15, 23:16");
    expect(plain(whenText(at(11, 28, 14, 40, 2025), now))).toBe("Nov 28, 2025, 14:40");
    expect(dayText(at(12, 15), now)).toBe("Dec 15");
    expect(dayText(at(1, 15, 12, 0, 2027), now)).toBe("Jan 15");
    expect(relativeWhen(null, now)).toBe("Unknown date");
  });

  it("opens the card with the last one", () => {
    expect(lastBackupText(at(12, 18, 19, 13), now)).toBe("Last backup today at 19:13");
    expect(lastBackupText(at(12, 17, 19, 13), now)).toBe("Last backup yesterday at 19:13");
    expect(plain(lastBackupText(at(12, 2, 19, 13), now))).toBe("Last backup on Dec 2, 19:13");
  });
});

describe("a set's line", () => {
  it("leads a daily set with its time and says what is inside", () => {
    const line = setLine(set(), "2.0.0", now);
    expect(line).toMatchObject({ icon: "calendar-clock", special: false });
    expect(plain(line.title)).toBe("Dec 15, 23:16");
    expect(line.facts).toBe("1 playlist · 1,284 plays · 0.8 MB");
  });

  it("leaves zeros out, and names a version only when it is another", () => {
    const empty = set({ counts: { favorites: 3, playlists: 0, playlist_entries: 0 }, plays: 0, app_version: "2.0.0-2" });
    expect(setLine(empty, "2.0.0", now).facts).toBe("0.8 MB · made by OxiTide 2.0.0-2");
  });

  it("leads one from before a change with the change, and one you made with that", () => {
    const before = setLine(set({ reason: "playlist-delete", subject: { id: "p", name: "Road trip" } }), "2.0.0", now);
    expect(before).toMatchObject({ icon: "bookmark", special: true, title: "Before deleting Road trip" });
    expect(plain(before.facts)).toBe("Dec 15, 23:16 · 1 playlist · 1,284 plays · 0.8 MB");
    expect(setLine(set({ reason: "playlist-delete" }), "2.0.0", now).title).toBe("Before deleting a playlist");
    expect(setLine(set({ reason: "from-the-future" }), "2.0.0", now).title).toBe("Unknown reason");
    const mine = setLine(set({ reason: "manual" }), "2.0.0", now);
    expect(mine).toMatchObject({ icon: "save", title: "Made by you" });
    expect(mine.facts).toMatch(/kept until you delete it$/);
  });

  it("gives every lock its reason", () => {
    expect(lockText(set())).toBeNull();
    for (const lock of ["newest", "problem", "foreign"] as const) expect(lockText(set({ lock }))).toBeTruthy();
  });
});

describe("earlier data", () => {
  const data: EarlierDataDto = {
    name: "config.v1-backup-2026-12-02",
    kind: "v1_copy",
    at: at(12, 2),
    bytes: 3.4 * 1024 * 1024,
    settings: true,
    history: true,
    queue: true,
  };
  it("says what the copy holds", () => {
    expect(earlierLine(data, now)).toEqual({
      title: "OxiTide 1.x data",
      facts: "Copied on Dec 2 · settings, history, and queue · 3.4 MB",
    });
    expect(earlierLine({ ...data, kind: "v2_set_aside" }, now).facts).toBe(
      "Set aside on Dec 2, when you went back to 1.x · 3.4 MB",
    );
  });
});

const none: RestoreRollback = {
  playlists_added: [],
  playlists_changed: [],
  playlists_back: [],
  favorites_added: 0,
  favorites_back: 0,
  plays_added: 0,
  plays_back: 0,
  queue: null,
  settings: 0,
  sources: false,
  library_closed: false,
};

const same: RestorePlanDto = {
  created_at: at(12, 15),
  library: { state: "same" },
  history: { state: "same" },
  queue: { state: "same" },
  settings: { state: "same" },
  sources: { state: "same" },
  rollback: null,
  subject: null,
};

describe("the restore list", () => {
  const text = (plan: Partial<RestorePlanDto>, key: string, old = false) => {
    const row = partRows({ ...same, ...plan }, old, now).find((entry) => entry.key === key);
    return { text: row?.text, offered: row?.offered, restarts: row?.restarts };
  };
  const trip = { id: "a", name: "Road trip", count: 5 };

  it("offers only what differs", () => {
    expect(partRows(same, false, now).map((row) => row.offered)).toEqual([false, false, false, false, false]);
    expect(text({}, "queue").text).toBe("Same as now.");
    expect(text({}, "history").text).toBe("Already in your history: every play in this backup is there.");
  });

  it("says exactly what a tick does", () => {
    const library = (playlists: (typeof trip)[], favorites: number) =>
      text({ library: { state: "differs", playlists, favorites } }, "library").text;
    expect(library([trip], 0)).toBe("Brings back Road trip, which you no longer have. Your other playlists stay.");
    expect(library([trip, trip], 0)).toBe("Brings back 2 playlists you no longer have. Your other playlists stay.");
    expect(library([], 1)).toBe("Brings back 1 favorite you no longer have. Your playlists stay.");
    expect(library([trip], 2)).toBe(
      "Brings back 1 playlist and 2 favorites you no longer have. Nothing of yours is removed.",
    );
    expect(text({ history: { state: "differs", plays: 12 } }, "history")).toEqual({
      text: "Adds 12 plays you don't have. Nothing is removed.",
      offered: true,
      restarts: false,
    });
    const queue = (n: number, then: number) => text({ queue: { state: "differs", now: n, then } }, "queue").text;
    expect(queue(18, 42)).toBe("Your 18 tracks are replaced by the backup's 42.");
    expect(queue(1, 2)).toBe("Your 1 track is replaced by the backup's 2.");
    expect(queue(0, 42)).toBe("Your queue is empty now. The backup's 42 tracks come back.");
    expect(queue(18, 0)).toBe("Your queue is replaced by the backup's, which is empty.");
    expect(text({ settings: { state: "differs", count: 4 } }, "settings")).toEqual({
      text: "Puts 4 settings back as they were on Dec 15.",
      offered: true,
      restarts: true,
    });
    expect(text({ settings: { state: "differs", count: 1 } }, "settings").text).toBe(
      "Puts 1 setting back as it was on Dec 15.",
    );
    expect(text({ sources: { state: "differs", now: 2, then: 1, folders: true } }, "sources").text).toBe(
      "Puts your library folders back as they were on Dec 15: 1 folder instead of 2.",
    );
  });

  it("never offers plays a full history would drop again", () => {
    expect(text({ history: { state: "full", limit: 10000 } }, "history")).toMatchObject({
      text: "Your history is full at 10,000 plays, so this backup's older plays can't be added.",
      offered: false,
    });
  });

  it("speaks of 1.x data for the 1.x copy", () => {
    const plan = { library: { state: "absent" }, settings: { state: "differs", count: 9 } } as const;
    expect(text(plan, "library", true).text).toBe("Not in 1.x data. Yours stay as they are.");
    expect(text(plan, "settings", true).text).toBe("Puts 9 settings back as they were in 1.x.");
  });

  it("asks for the picked playlists only with their part ticked", () => {
    const picked = new Set(["a", "b"]);
    expect(choiceOf(new Set(["library", "queue"]), picked)).toEqual({
      playlists: ["a", "b"],
      favorites: true,
      history: false,
      queue: true,
      settings: false,
      sources: false,
    });
    expect(choiceOf(new Set(["history"]), picked)).toMatchObject({ playlists: [], favorites: false, history: true });
  });
});

describe("putting everything back", () => {
  it("is built from the parts that differ only", () => {
    const back = {
      ...none,
      playlists_added: ["A", "B", "C", "D", "E", "F"],
      plays_added: 18,
      playlists_back: ["Road trip"],
      queue: [18, 42] as [number, number],
      settings: 4,
    };
    expect(rollbackSentences(back, "Dec 15").join(" ")).toBe(
      "The 6 playlists and 18 plays added since Dec 15 are removed. Road trip comes back. " +
        "These go back too: queue and 4 settings. OxiTide restarts.",
    );
    expect(rollbackSentences({ ...none, settings: 1 }, "Dec 15")).toEqual([
      "This goes back too: 1 setting.",
      "OxiTide restarts.",
    ]);
  });

  it("never ends a sentence in two full stops after an abbreviated month", () => {
    expect(sentence("Zurück auf den Stand vom 22. Dez.. Dann neu.")).toBe("Zurück auf den Stand vom 22. Dez. Dann neu.");
    expect(rollbackItems({ ...none, settings: 4 }, "22. Dez.").goes).toEqual([
      "4 settings, back to how they were on 22. Dez.",
    ]);
  });

  it("names what goes and what comes back in the confirmation", () => {
    const { goes, returns } = rollbackItems(
      {
        ...none,
        playlists_added: ["A", "B", "C", "D", "E", "F", "G", "H"],
        playlists_changed: ["Focus"],
        plays_added: 1,
        queue: [18, 42],
        settings: 4,
        sources: true,
        playlists_back: ["Road trip"],
        plays_back: 2,
      },
      "Dec 15",
    );
    expect(goes).toEqual([
      "The 8 playlists made since Dec 15: A, B, C, D, E, F, and 2 more.",
      "What you changed since Dec 15 in this playlist: Focus.",
      "1 play since Dec 15, from your history and stats.",
      "Your queue of 18 tracks, for the backup's 42.",
      "4 settings, back to how they were on Dec 15.",
      "Your sources and library folders, back to the backup's.",
    ]);
    expect(returns).toEqual(["Road trip comes back.", "2 plays come back."]);
    expect(nameList(["A", "B"])).toBe("A and B");
  });
});
