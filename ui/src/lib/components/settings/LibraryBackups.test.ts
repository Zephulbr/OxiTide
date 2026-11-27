// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import type { BackupSetDto } from "../../api";
import { systemClock } from "../../clock.svelte";

const mocks = vi.hoisted(() => ({
  api: {
    libraryBackups: vi.fn(),
    libraryRestore: vi.fn(),
  },
}));

vi.mock("../../api", () => ({ api: mocks.api }));

import LibraryBackups from "./LibraryBackups.svelte";

const readable: BackupSetDto = {
  name: "20261110T083000Z-daily",
  reason: "daily",
  created_at: "2026-11-10T08:30:00Z",
  app_version: "1.1.3",
  schema_version: 3,
  counts: { favorites: 2, playlists: 1, playlist_entries: 5 },
  readable: true,
  problem: null,
};

const unreadable: BackupSetDto = {
  name: "20261101T120000Z-migration",
  reason: "migration",
  created_at: null,
  app_version: null,
  schema_version: null,
  counts: null,
  readable: false,
  problem: "the manifest does not match its copy",
};

beforeEach(() => {
  mocks.api.libraryBackups.mockResolvedValue([readable, unreadable]);
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("the library backups list", () => {
  it("lists each set with its reason, counts and app version", async () => {
    render(LibraryBackups);
    expect(await screen.findByText("Daily backup")).toBeTruthy();
    expect(screen.getByText("2 favorites · 1 playlist · 5 playlist entries")).toBeTruthy();
    expect(screen.getByText("Made by OxiTide 1.1.3")).toBeTruthy();
    expect(screen.getByText("Before a library upgrade")).toBeTruthy();
  });

  it.each([
    ["h24", "Nov 10, 2026, 16:30"],
    ["h12", "Nov 10, 2026, 4:30 PM"],
    [null, "Nov 10, 2026, 4:30 PM"],
  ] as const)("writes each set's time on the system's clock, and the restore dialog's: %s", async (choice, shown) => {
    const clock = vi.spyOn(systemClock, "choice", "get").mockReturnValue(choice);
    try {
      // 16:30 local time, whatever the machine's zone.
      const created_at = new Date(2026, 10, 10, 16, 30).toISOString();
      mocks.api.libraryBackups.mockResolvedValue([{ ...readable, created_at }]);
      render(LibraryBackups);
      await screen.findByText("Daily backup");
      const plain = (text: string | null | undefined) => text?.replace(/\s/g, " ") ?? "";
      expect(plain(document.querySelector(".when")?.textContent)).toBe(shown);
      await fireEvent.click(screen.getByRole("button", { name: "Restore…" }));
      expect(plain(screen.getByRole("dialog").textContent)).toContain(shown);
    } finally {
      clock.mockRestore();
    }
  });

  it("offers Restore only for a set that can be read, and says why the other cannot", async () => {
    render(LibraryBackups);
    await screen.findByText("Daily backup");
    expect(screen.getAllByRole("button", { name: "Restore…" })).toHaveLength(1);
    expect(screen.getByText("This set can't be restored: the manifest does not match its copy")).toBeTruthy();
  });

  it("reads an unknown reason as unknown, not as its raw code", async () => {
    mocks.api.libraryBackups.mockResolvedValue([{ ...readable, reason: "from-the-future" }]);
    render(LibraryBackups);
    expect(await screen.findByText("Unknown reason")).toBeTruthy();
    expect(screen.queryByText("from-the-future")).toBeNull();
  });

  it("says when there are no backups yet", async () => {
    mocks.api.libraryBackups.mockResolvedValue([]);
    render(LibraryBackups);
    expect(await screen.findByText(/No backups yet/)).toBeTruthy();
  });

  it("shows why the list could not be read", async () => {
    // Tauri rejects with the message itself, not an Error object.
    mocks.api.libraryBackups.mockRejectedValue("the backup folder is missing");
    render(LibraryBackups);
    expect(await screen.findByText("the backup folder is missing")).toBeTruthy();
  });
});

describe("restoring a backup", () => {
  it("restores the set without the session and history files unless the box is checked", async () => {
    mocks.api.libraryRestore.mockReturnValue(new Promise(() => {}));
    render(LibraryBackups);
    await fireEvent.click(await screen.findByRole("button", { name: "Restore…" }));
    const dialog = screen.getByRole("dialog", { name: "Restore this backup?" });
    expect((within(dialog).getByRole("checkbox") as HTMLInputElement).checked).toBe(false);
    await fireEvent.click(within(dialog).getByRole("button", { name: "Restore and restart" }));
    await waitFor(() => expect(mocks.api.libraryRestore).toHaveBeenCalledWith(readable.name, false));
  });

  it("restores with the session and history files when the box is checked", async () => {
    mocks.api.libraryRestore.mockReturnValue(new Promise(() => {}));
    render(LibraryBackups);
    await fireEvent.click(await screen.findByRole("button", { name: "Restore…" }));
    const dialog = screen.getByRole("dialog", { name: "Restore this backup?" });
    await fireEvent.click(within(dialog).getByLabelText("Also restore session and history files"));
    await fireEvent.click(within(dialog).getByRole("button", { name: "Restore and restart" }));
    await waitFor(() => expect(mocks.api.libraryRestore).toHaveBeenCalledWith(readable.name, true));
  });

  it("stays busy while the restore runs, and ignores Escape until it is done", async () => {
    mocks.api.libraryRestore.mockReturnValue(new Promise(() => {}));
    render(LibraryBackups);
    await fireEvent.click(await screen.findByRole("button", { name: "Restore…" }));
    const dialog = screen.getByRole("dialog", { name: "Restore this backup?" });
    await fireEvent.click(within(dialog).getByRole("button", { name: "Restore and restart" }));
    expect(await within(dialog).findByText("Restoring. OxiTide restarts when it is done.")).toBeTruthy();
    expect((within(dialog).getByRole("button", { name: "Cancel" }) as HTMLButtonElement).disabled).toBe(true);
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.getByRole("dialog", { name: "Restore this backup?" })).toBeTruthy();
  });

  it("shows a refused restore, keeps the app running, and offers a retry", async () => {
    mocks.api.libraryRestore.mockRejectedValueOnce("a read of the library is still running");
    render(LibraryBackups);
    await fireEvent.click(await screen.findByRole("button", { name: "Restore…" }));
    const dialog = screen.getByRole("dialog", { name: "Restore this backup?" });
    await fireEvent.click(within(dialog).getByRole("button", { name: "Restore and restart" }));
    expect(await within(dialog).findByText("a read of the library is still running")).toBeTruthy();
    const retry = within(dialog).getByRole("button", { name: "Retry" }) as HTMLButtonElement;
    expect(retry.disabled).toBe(false);
    mocks.api.libraryRestore.mockReturnValue(new Promise(() => {}));
    await fireEvent.click(retry);
    await waitFor(() => expect(mocks.api.libraryRestore).toHaveBeenCalledTimes(2));
  });
});
