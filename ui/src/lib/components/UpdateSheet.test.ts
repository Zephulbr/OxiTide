// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/svelte";
import type { ReleaseEntry, UpdateInfo, UpdateProgress } from "../api";

const mocks = vi.hoisted(() => ({
  api: {
    getUpdateSupport: vi.fn(async () => ({ supported: true, reason: null, current_version: "1.1.16", check_on_start: true })),
    openExternal: vi.fn(async () => {}),
    getWhatsNew: vi.fn(async () => null),
    markNotesSeen: vi.fn(async () => {}),
  },
}));

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock("../api", () => ({
  api: mocks.api,
  UPDATE_AVAILABLE_EVENT: "update_available",
  UPDATE_PROGRESS_EVENT: "update_progress",
}));

import { createUpdates, type UpdateBackend } from "../updates.svelte";
import UpdateBadge from "./UpdateBadge.svelte";
import UpdateSheet from "./UpdateSheet.svelte";

const NEWEST: ReleaseEntry = {
  version: "2.0.0",
  summary: "OxiTide 2.0 plays your own files.",
  before: ["The first start moves your library to a new format."],
  sections: [
    { kind: "new", items: [{ text: "**Local files.** Add folders.", issues: [] }] },
    { kind: "fixes", items: [{ text: "**A fix.** Done.", issues: [54] }] },
  ],
};
const OLDER: ReleaseEntry = {
  version: "1.2.1",
  summary: "OxiTide 1.2.1 fixes a thing.",
  before: [],
  sections: [{ kind: "improvements", items: [{ text: "**Better.** Faster.", issues: [] }] }],
};

function info(): UpdateInfo {
  return { version: "2.0.0", current_version: "1.2.0", notes: null, date: null, changelog: [NEWEST, OLDER], skipped: false };
}

async function setup(playing = true) {
  let progress: ((p: UpdateProgress) => void) | null = null;
  let settle: (() => void) | null = null;
  const backend: UpdateBackend = {
    check: vi.fn(async () => info()),
    status: vi.fn(async () => ({ update: info(), phase: "available" as const, progress: null })),
    download: vi.fn(() => new Promise<void>((resolve) => (settle = resolve))),
    cancel: vi.fn(async () => {}),
    install: vi.fn(async () => {}),
    skip: vi.fn(async () => {}),
    onFound: () => () => {},
    onProgress: (callback) => {
      progress = callback;
      return () => {};
    },
  };
  const updates = createUpdates(() => backend);
  await updates.attach({ toast: vi.fn(), playing: () => playing, finishTrack: async () => true });
  render(UpdateSheet, { updates });
  return {
    updates,
    backend,
    progress: (p: UpdateProgress) => progress?.(p),
    finish: () => settle?.(),
  };
}

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("update sheet", () => {
  it("reviews every version since the installed one", async () => {
    const { updates } = await setup();
    updates.openReview();
    const dialog = await screen.findByRole("dialog", { name: "OxiTide 2.0.0" });
    expect(within(dialog).getByRole("alert").textContent).toContain("Before you update:");
    expect(within(dialog).getByRole("heading", { name: "New" })).toBeTruthy();
    expect(within(dialog).getByRole("heading", { name: "Fixes" })).toBeTruthy();
    expect(within(dialog).getByText("New", { selector: ".tag" })).toBeTruthy();
    // The older version is folded to its summary until opened.
    expect(within(dialog).queryByRole("heading", { name: "Improvements" })).toBeNull();
    await fireEvent.click(within(dialog).getByRole("button", { name: /1\.2\.1/ }));
    expect(within(dialog).getByRole("heading", { name: "Improvements" })).toBeTruthy();
  });

  it("issue chips open the issue in the browser", async () => {
    const { updates } = await setup();
    updates.openReview();
    const chip = await screen.findByRole("link", { name: "#54" });
    await fireEvent.click(chip);
    expect(mocks.api.openExternal).toHaveBeenCalledWith("https://github.com/Zephulbr/OxiTide/issues/54");
  });

  it("downloads, then restarts with the music continuing", async () => {
    const { updates, backend, progress, finish } = await setup(true);
    updates.openReview();
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByRole("button", { name: "Skip this version" })).toBeTruthy();
    await fireEvent.click(within(dialog).getByRole("button", { name: "Update now" }));
    expect(backend.download).toHaveBeenCalledOnce();
    progress({ downloaded: 7_300_000, total: 14_600_000 });
    expect(await within(dialog).findByText("7.3 MB of 14.6 MB")).toBeTruthy();
    expect(within(dialog).getByRole("progressbar")).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: "Keep listening" })).toBeTruthy();
    finish();
    const restart = await within(dialog).findByRole("button", { name: "Restart now" });
    expect(within(dialog).getByText("After the restart, OxiTide continues where you left off.")).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: "After this track" })).toBeTruthy();
    await fireEvent.click(restart);
    expect(backend.install).toHaveBeenCalledWith(true);
  });

  it("offers After this track only while something plays", async () => {
    const { updates, finish } = await setup(false);
    updates.openReview();
    const dialog = await screen.findByRole("dialog");
    await fireEvent.click(within(dialog).getByRole("button", { name: "Update now" }));
    finish();
    await within(dialog).findByRole("button", { name: "Restart now" });
    expect(within(dialog).queryByRole("button", { name: "After this track" })).toBeNull();
  });

  it("Keep listening closes the sheet while the download goes on", async () => {
    const { updates } = await setup();
    updates.openReview();
    const dialog = await screen.findByRole("dialog");
    await fireEvent.click(within(dialog).getByRole("button", { name: "Update now" }));
    await fireEvent.click(within(dialog).getByRole("button", { name: "Keep listening" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(updates.phase).toBe("downloading");
  });

  it("Escape closes it", async () => {
    const { updates } = await setup();
    updates.openReview();
    await screen.findByRole("dialog");
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(updates.sheet).toBeNull();
  });

  it("What's new leads to every release's notes", async () => {
    const { updates } = await setup();
    updates.showWhatsNew({ version: "1.2.1", major: false, entries: [OLDER] });
    const dialog = await screen.findByRole("dialog", { name: "What's new in 1.2.1" });
    expect(within(dialog).getByText("This version")).toBeTruthy();
    await fireEvent.click(within(dialog).getByRole("button", { name: "All release notes" }));
    const history = await screen.findByRole("dialog", { name: "Release notes" });
    expect(within(history).getByText("Installed")).toBeTruthy();
    expect(within(history).getByRole("button", { name: /1\.1\.16/ })).toBeTruthy();
    // The header's × and the footer button are both "Close".
    const closes = within(history).getAllByRole("button", { name: "Close" });
    await fireEvent.click(closes[closes.length - 1]);
    expect(updates.sheet).toBeNull();
  });

  it("a major update without a Welcome screen greets by name", async () => {
    const { updates } = await setup();
    updates.showWhatsNew({ version: "3.0.0", major: true, entries: [NEWEST] });
    expect(await screen.findByRole("dialog", { name: "Welcome to OxiTide 3.0" })).toBeTruthy();
  });

  it("2.0 has its own Welcome screen, whose Release notes open this sheet over it", async () => {
    const { updates } = await setup();
    updates.showWhatsNew({ version: "2.0.0", major: true, entries: [NEWEST] });
    expect(updates.sheet).toBeNull();
    expect(updates.welcome?.version).toBe("2.0.0");
    updates.openWelcomeNotes();
    expect(await screen.findByRole("dialog", { name: "What's new in 2.0.0" })).toBeTruthy();
    updates.close();
    expect(updates.welcome).not.toBeNull();
    updates.closeWelcome();
    expect(updates.welcome).toBeNull();
  });

  it("closing the Welcome screen says where to find it again, unless it was opened from there", async () => {
    const { updates } = await setup();
    updates.showWhatsNew({ version: "2.0.0", major: true, entries: [NEWEST] });
    expect(updates.closeWelcome()).toBe(true);
    expect(updates.closeWelcome()).toBe(false);
    updates.openWelcome();
    expect(updates.welcome).not.toBeNull();
    expect(updates.closeWelcome()).toBe(false);
  });

  it("the Welcome screen's notes count as seen only once it shows", async () => {
    const { updates } = await setup();
    mocks.api.getWhatsNew.mockResolvedValueOnce({ mode: "sheet", since: "1.2.1", current: "2.0.0" } as never);
    await updates.announceWhatsNew();
    expect(updates.welcome?.version).toBe("2.0.0");
    // It waits behind the login, setup or the mini player.
    expect(mocks.api.markNotesSeen).not.toHaveBeenCalled();
    updates.welcomeShown();
    updates.welcomeShown();
    expect(mocks.api.markNotesSeen).toHaveBeenCalledOnce();
  });
});

describe("before you update", () => {
  it("renders bold and code in its items, never the marks (BK-D3)", async () => {
    const plain = NEWEST.before;
    NEWEST.before = ["**Your 1.x data is copied first.** It goes to `config.v1-backup-<date>`."];
    try {
      const { updates } = await setup();
      updates.openReview();
      const dialog = await screen.findByRole("dialog", { name: "OxiTide 2.0.0" });
      const alert = within(dialog).getByRole("alert");
      const bold = [...alert.querySelectorAll("strong")].map((node) => node.textContent);
      expect(bold).toEqual(["Before you update:", "Your 1.x data is copied first."]);
      expect(alert.querySelector("code")?.textContent).toBe("config.v1-backup-<date>");
      expect(alert.textContent).not.toMatch(/\*\*|`/);
    } finally {
      NEWEST.before = plain;
    }
  });
});

describe("update badge", () => {
  it("follows the update from available to ready", async () => {
    const { updates, progress, finish } = await setup();
    render(UpdateBadge, { updates, placement: "caption" });
    await updates.check();
    const badge = await screen.findByRole("button", { name: "Update" });
    expect(badge.getAttribute("title")).toBe("OxiTide 2.0.0 is available.");
    const download = updates.download();
    progress({ downloaded: 1, total: 4 });
    expect(await screen.findByRole("button", { name: "25%" })).toBeTruthy();
    finish();
    await download;
    expect(await screen.findByRole("button", { name: "Restart to update" })).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Restart to update" }));
    expect(updates.sheet).toBe("review");
  });

  it("shows a card with both lines in the sidebar", async () => {
    const { updates } = await setup();
    render(UpdateBadge, { updates, placement: "sidebar" });
    await updates.check();
    const card = await screen.findByRole("button", { name: /OxiTide 2\.0\.0 is available\./ });
    expect(card.textContent).toContain("What's new");
  });
});
