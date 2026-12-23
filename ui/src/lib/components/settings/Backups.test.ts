// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BackupsDto, BackupSetDto, EarlierDataDto, RestorePlanDto, RestoreRollback } from "../../api";
import { menu } from "../../menu.svelte";
import type { Toasts } from "../../toasts.svelte";

const mocks = vi.hoisted(() => ({
  api: {
    libraryBackups: vi.fn(),
    libraryBackupNow: vi.fn(),
    libraryBackupFolder: vi.fn(),
    libraryBackupDeletePlan: vi.fn(),
    libraryBackupDelete: vi.fn(),
    libraryRestorePlan: vi.fn(),
    libraryRestoreParts: vi.fn(),
    libraryRestore: vi.fn(),
    earlierData: vi.fn(),
    earlierDataFolder: vi.fn(),
    earlierDataDelete: vi.fn(),
  },
}));
vi.mock("../../api", () => ({ api: mocks.api }));

import Backups from "./Backups.svelte";
import EarlierData from "./EarlierData.svelte";

const { api } = mocks;
const toasts = { show: vi.fn() } as unknown as Toasts;

function set(name: string, over: Partial<BackupSetDto> = {}): BackupSetDto {
  return {
    name,
    reason: "daily",
    subject: null,
    created_at: new Date(2020, 11, 15, 23, 16).toISOString(),
    app_version: "2.0.0",
    counts: { favorites: 0, playlists: 1, playlist_entries: 5 },
    plays: 12,
    bytes: 1024 * 1024,
    readable: true,
    problem: null,
    lock: null,
    after_problem: false,
    ...over,
  };
}

function backups(sets: BackupSetDto[], over: Partial<BackupsDto> = {}): BackupsDto {
  return { app_version: "2.0.0", sets, problem: null, kept_daily: 7, kept_before_change: 5, ...over };
}

const rollback: RestoreRollback = {
  playlists_added: ["Gym"],
  playlists_changed: [],
  playlists_back: ["Road trip", "Focus"],
  favorites_added: 0,
  favorites_back: 0,
  plays_added: 3,
  plays_back: 0,
  queue: [18, 42],
  settings: 0,
  sources: false,
  library_closed: false,
};

const plan: RestorePlanDto = {
  created_at: new Date(2020, 11, 15, 23, 16).toISOString(),
  library: {
    state: "differs",
    playlists: [
      { id: "oxitide:a", name: "Road trip", count: 5 },
      { id: "oxitide:b", name: "Focus", count: 9 },
    ],
    favorites: 0,
  },
  history: { state: "same" },
  queue: { state: "differs", now: 18, then: 42 },
  settings: { state: "same" },
  sources: { state: "same" },
  rollback,
  subject: null,
};

beforeEach(() => {
  api.libraryBackups.mockResolvedValue(backups([set("one", { lock: "newest" }), set("two")]));
  api.libraryRestorePlan.mockResolvedValue(plan);
  api.libraryRestoreParts.mockResolvedValue(undefined);
  api.libraryBackupDelete.mockResolvedValue(undefined);
  api.libraryBackupNow.mockResolvedValue("three");
  api.earlierDataDelete.mockResolvedValue(undefined);
});
afterEach(() => {
  menu.close(false);
  cleanup();
  vi.clearAllMocks();
});

const button = (name: string | RegExp) => screen.getByRole<HTMLButtonElement>("button", { name });
const rows = () => screen.getAllByRole("listitem");

async function openRestore(index = 0) {
  render(Backups, { toasts });
  await fireEvent.click((await screen.findAllByRole("button", { name: "Restore…" }))[index]);
  return within(await screen.findByRole("dialog"));
}

describe("the Backups card", () => {
  it("shows the five newest, then the rest", async () => {
    api.libraryBackups.mockResolvedValue(backups(Array.from({ length: 7 }, (_, n) => set(`s${n}`))));
    render(Backups, { toasts });
    await screen.findByText("7 backups, 7.0 MB");
    expect(screen.getAllByRole("button", { name: "Restore…" })).toHaveLength(5);
    await fireEvent.click(button("Show 2 older"));
    expect(screen.getAllByRole("button", { name: "Restore…" })).toHaveLength(7);
    expect(button("Show fewer")).toBeTruthy();
  });

  it("tells how long backups are kept on a press, and Escape closes it", async () => {
    render(Backups, { toasts });
    const info = await screen.findByRole("button", { name: "How long backups are kept" });
    expect(screen.queryByText(/newest 7 daily backups and 5 taken/)).toBeNull();
    await fireEvent.click(info);
    expect(screen.getByText(/newest 7 daily backups and 5 taken/).getAttribute("role")).toBe("status");
    expect(info.getAttribute("aria-expanded")).toBe("true");
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(info.getAttribute("aria-expanded")).toBe("false");
  });

  it("locks a set with its reason, in the row and in its menu", async () => {
    render(Backups, { toasts });
    const reason = "OxiTide keeps the newest backup that restores.";
    expect(await screen.findByRole("img", { name: reason })).toBeTruthy();
    const more = screen.getAllByRole("button", { name: "More for this backup" });
    await fireEvent.click(more[0]);
    expect(menu.open?.items.find((item) => item.id === "delete")?.disabled).toBe(true);
    expect(menu.open?.items.find((item) => item.note)?.label).toBe(reason);
    await fireEvent.click(more[1]);
    expect(menu.open?.items.find((item) => item.id === "delete")?.disabled).toBe(false);
    expect(menu.open?.items.some((item) => item.note)).toBe(false);
  });

  it("offers to delete a damaged set, not to restore it", async () => {
    api.libraryBackups.mockResolvedValue(
      backups([set("bad", { readable: false, problem: "library.db is damaged" })]),
    );
    render(Backups, { toasts });
    expect(await screen.findByText("This backup can't be restored: library.db is damaged")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Restore…" })).toBeNull();
    expect(button("Delete…")).toBeTruthy();
  });

  it("puts a standing problem first, with the way back", async () => {
    api.libraryBackups.mockResolvedValue(
      backups([set("after", { after_problem: true }), set("before", { lock: "problem" })], {
        problem: { since: new Date(2020, 11, 17, 8, 40).toISOString(), restore_from: "before" },
      }),
    );
    render(Backups, { toasts });
    await screen.findByText(/have had a problem since Dec 17, 2020/);
    expect(rows()[1].textContent).toContain("Taken after the problem began");
    await fireEvent.click(button(/^Restore from Dec 15, 2020/));
    await screen.findByRole("dialog");
    expect(api.libraryRestorePlan).toHaveBeenCalledWith({ kind: "set", name: "before" });
    await waitFor(() =>
      expect(screen.getByRole<HTMLInputElement>("checkbox", { name: /Playlists and favorites/ }).checked).toBe(true),
    );
  });

  it("backs up now and lists the new set", async () => {
    render(Backups, { toasts });
    await screen.findByText("2 backups, 2.0 MB");
    await fireEvent.click(button("Back up now"));
    await waitFor(() => expect(api.libraryBackups).toHaveBeenCalledTimes(2));
    expect(toasts.show).toHaveBeenCalledWith("Backup made.", { severity: "success" });
  });
});

describe("the restore list", () => {
  it("starts with nothing ticked, and a part that is the same has no box", async () => {
    const dialog = await openRestore();
    await dialog.findByText("What do you want back from this backup?");
    const boxes = dialog.getAllByRole<HTMLInputElement>("checkbox");
    expect(boxes).toHaveLength(2);
    expect(boxes.some((box) => box.checked)).toBe(false);
    expect(dialog.getByRole<HTMLButtonElement>("button", { name: "Restore" }).disabled).toBe(true);
    expect(dialog.getByRole("group", { name: "What do you want back from this backup?" })).toBeTruthy();
  });

  it("lets you pick playlists, and restarts only for what needs it", async () => {
    const dialog = await openRestore();
    await fireEvent.click(await dialog.findByRole("checkbox", { name: /Playlists and favorites/ }));
    expect(dialog.getByRole("status").textContent).not.toContain("restarts");
    await fireEvent.click(dialog.getByRole("checkbox", { name: /Focus/ }));
    await fireEvent.click(dialog.getByRole("checkbox", { name: /^Queue/ }));
    expect(dialog.getByRole("status").textContent).toContain("OxiTide restarts when it's done.");
    await fireEvent.click(dialog.getByRole("checkbox", { name: /^Queue/ }));
    await fireEvent.click(dialog.getByRole("button", { name: "Restore" }));
    expect(api.libraryRestoreParts).toHaveBeenCalledWith(
      { kind: "set", name: "one" },
      { playlists: ["oxitide:a"], favorites: true, history: false, queue: false, settings: false, sources: false },
    );
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(api.libraryBackups).toHaveBeenCalledTimes(2);
  });

  it("has nothing to do with every playlist unticked", async () => {
    const dialog = await openRestore();
    await fireEvent.click(await dialog.findByRole("checkbox", { name: /Playlists and favorites/ }));
    await fireEvent.click(dialog.getByRole("checkbox", { name: /Focus/ }));
    await fireEvent.click(dialog.getByRole("checkbox", { name: /Road trip/ }));
    expect(dialog.getByRole<HTMLButtonElement>("button", { name: "Restore" }).disabled).toBe(true);
  });

  it("names a single playlist without a list to pick from", async () => {
    api.libraryRestorePlan.mockResolvedValue({
      ...plan,
      library: { state: "differs", playlists: [{ id: "oxitide:a", name: "Road trip", count: 5 }], favorites: 0 },
    });
    const dialog = await openRestore();
    await fireEvent.click(await dialog.findByRole("checkbox", { name: /Playlists and favorites/ }));
    expect(dialog.getAllByRole("checkbox")).toHaveLength(2);
  });

  it("offers only Close when nothing differs", async () => {
    const same = { state: "same" } as const;
    api.libraryRestorePlan.mockResolvedValue({ ...plan, library: same, queue: same, rollback: null });
    const dialog = await openRestore();
    await dialog.findByText("This backup has nothing that differs from now.");
    expect(dialog.queryByRole("button", { name: "Restore" })).toBeNull();
    expect(dialog.queryByRole("button", { name: "More options…" })).toBeNull();
  });

  it("asks in the same dialog before it puts everything back, and ignores the ticks", async () => {
    const dialog = await openRestore();
    await fireEvent.click(await dialog.findByRole("checkbox", { name: /^Queue/ }));
    await fireEvent.click(dialog.getByRole("button", { name: "More options…" }));
    await fireEvent.click(dialog.getByRole("button", { name: "Put everything back…" }));
    expect(screen.getAllByRole("dialog")).toHaveLength(1);
    expect(screen.getByRole("dialog", { name: "Put everything back as it was on Dec 15, 2020?" })).toBeTruthy();
    expect(dialog.getByText("The playlist made since Dec 15, 2020: Gym.")).toBeTruthy();
    expect(dialog.getByText("Road trip and Focus come back.")).toBeTruthy();

    await fireEvent.click(dialog.getByRole("button", { name: "Cancel" }));
    expect(dialog.getByRole<HTMLInputElement>("checkbox", { name: /^Queue/ }).checked).toBe(true);
    await fireEvent.click(dialog.getByRole("button", { name: "Put everything back…" }));
    await fireEvent.click(dialog.getByRole("button", { name: "Put everything back" }));
    expect(api.libraryRestore).toHaveBeenCalledWith("one");
    expect(api.libraryRestoreParts).not.toHaveBeenCalled();
  });

  it("stays open with the reason when it fails", async () => {
    api.libraryRestoreParts.mockRejectedValue("the disk is full");
    const dialog = await openRestore();
    await fireEvent.click(await dialog.findByRole("checkbox", { name: /^Queue/ }));
    await fireEvent.click(dialog.getByRole("button", { name: "Restore" }));
    expect(await dialog.findByText(/the disk is full/)).toBeTruthy();
    expect(dialog.getByRole<HTMLButtonElement>("button", { name: "Restore" }).disabled).toBe(false);
  });
});

describe("a set taken before a playlist was deleted", () => {
  const subject = { id: "oxitide:a", name: "Road trip", count: 5, covers: [], place: "deleted", deleted_at: 5 } as const;

  it("opens on bringing it back, and changes nothing else", async () => {
    api.libraryRestorePlan.mockResolvedValue({ ...plan, subject });
    await openRestore();
    const dialog = within(await screen.findByRole("dialog", { name: "Bring back Road trip?" }));
    expect(dialog.getByText(/comes back from there, tracks and all/)).toBeTruthy();
    await fireEvent.click(dialog.getByRole("button", { name: "Bring back" }));
    expect(api.libraryRestoreParts).toHaveBeenCalledWith(
      { kind: "set", name: "one" },
      { playlists: ["oxitide:a"], favorites: false, history: false, queue: false, settings: false, sources: false },
    );
  });

  it("leads to the whole list with the playlists ticked", async () => {
    api.libraryRestorePlan.mockResolvedValue({ ...plan, subject: { ...subject, place: "gone", deleted_at: null } });
    await openRestore();
    await fireEvent.click(await screen.findByRole("button", { name: "Restore something else from this backup…" }));
    expect(screen.getByRole<HTMLInputElement>("checkbox", { name: /Playlists and favorites/ }).checked).toBe(true);
  });

  it("opens on the list when the playlist is there", async () => {
    api.libraryRestorePlan.mockResolvedValue({ ...plan, subject: { ...subject, place: "here", deleted_at: null } });
    const dialog = await openRestore();
    expect(await dialog.findByText("What do you want back from this backup?")).toBeTruthy();
  });
});

describe("deleting a backup", () => {
  async function openDelete() {
    render(Backups, { toasts });
    await fireEvent.click((await screen.findAllByRole("button", { name: "More for this backup" }))[1]);
    menu.open?.items.find((item) => item.id === "delete")?.run();
    return within(await screen.findByRole("dialog", { name: "Delete this backup?" }));
  }

  it("says where its playlist still is, then deletes it", async () => {
    api.libraryBackupDeletePlan.mockResolvedValue({
      playlists: 1,
      last_copies: [],
      subject: { name: "Road trip", here: false, until: new Date(2021, 0, 15).getTime(), other_backups: 6 },
    });
    const dialog = await openDelete();
    await dialog.findByText("Road trip is still in Recently deleted until Jan 15, 2021, and in 6 other backups.");
    await fireEvent.click(dialog.getByRole("button", { name: "Delete" }));
    expect(api.libraryBackupDelete).toHaveBeenCalledWith("two");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("warns about a last copy and offers to bring it back first", async () => {
    api.libraryBackupDeletePlan.mockResolvedValue({
      playlists: 1,
      last_copies: [{ id: "oxitide:a", name: "Road trip" }],
      subject: null,
    });
    const dialog = await openDelete();
    await dialog.findByText(/This is the last copy of Road trip\. .* so it can't be brought back after this\./);
    await fireEvent.click(dialog.getByRole("button", { name: "Bring back Road trip first…" }));
    expect(api.libraryRestorePlan).toHaveBeenCalledWith({ kind: "set", name: "two" });
    expect(api.libraryBackupDelete).not.toHaveBeenCalled();
  });

  it("does not delete before it knows what would be lost", async () => {
    api.libraryBackupDeletePlan.mockReturnValue(new Promise(() => {}));
    const dialog = await openDelete();
    expect(dialog.getByRole<HTMLButtonElement>("button", { name: "Delete" }).disabled).toBe(true);
  });
});

describe("earlier OxiTide data", () => {
  const copy: EarlierDataDto = {
    name: "config.v1-backup-2020-12-02",
    kind: "v1_copy",
    at: new Date(2020, 11, 2).toISOString(),
    bytes: 1024 * 1024,
    settings: true,
    history: true,
    queue: true,
  };

  it("has no card without any", async () => {
    api.earlierData.mockResolvedValue([]);
    render(EarlierData, { toasts });
    await waitFor(() => expect(api.earlierData).toHaveBeenCalled());
    expect(screen.queryByText("Earlier OxiTide data")).toBeNull();
  });

  it("brings in 1.x data through the same list", async () => {
    api.earlierData.mockResolvedValue([copy, { ...copy, name: "v2-set-aside-2020-12-19", kind: "v2_set_aside" }]);
    render(EarlierData, { toasts });
    await fireEvent.click(await screen.findByRole("button", { name: "Bring in…" }));
    expect(await screen.findByText("What do you want to bring in from your 1.x data?")).toBeTruthy();
    expect(api.libraryRestorePlan).toHaveBeenCalledWith({ kind: "earlier", name: copy.name });
  });

  it("deletes the 1.x copy only once you are sure", async () => {
    api.earlierData.mockResolvedValue([copy]);
    render(EarlierData, { toasts });
    await fireEvent.click(await screen.findByRole("button", { name: "More for this data" }));
    menu.open?.items.find((item) => item.id === "delete")?.run();
    const dialog = within(await screen.findByRole("dialog", { name: "Delete your OxiTide 1.x copy?" }));
    const confirm = dialog.getByRole<HTMLButtonElement>("button", { name: "Delete" });
    expect(confirm.disabled).toBe(true);
    await fireEvent.click(dialog.getByRole("checkbox", { name: "I won't go back to OxiTide 1.x" }));
    await fireEvent.click(confirm);
    expect(api.earlierDataDelete).toHaveBeenCalledWith(copy.name);
  });
});
