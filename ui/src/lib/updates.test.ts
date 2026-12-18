import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { UpdateInfo, UpdateProgress, UpdateStatus } from "./api";

const mocks = vi.hoisted(() => ({
  api: {
    getUpdateSupport: vi.fn(async () => ({ supported: true, reason: null, current_version: "1.1.16", check_on_start: true })),
    getWhatsNew: vi.fn(),
    markNotesSeen: vi.fn(async () => {}),
  },
}));

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock("./api", () => ({
  api: mocks.api,
  UPDATE_AVAILABLE_EVENT: "update_available",
  UPDATE_PROGRESS_EVENT: "update_progress",
}));

import { createUpdates, type UpdateBackend } from "./updates.svelte";

function info(patch: Partial<UpdateInfo> = {}): UpdateInfo {
  return { version: "1.2.1", current_version: "1.2.0", notes: null, date: null, changelog: [], skipped: false, ...patch };
}

const NOTHING: UpdateStatus = { update: null, phase: null, progress: null };

function fake(status: UpdateStatus = NOTHING) {
  let found: ((info: UpdateInfo) => void) | null = null;
  let progress: ((p: UpdateProgress) => void) | null = null;
  let settle: { resolve: () => void; reject: (e: unknown) => void } | null = null;
  const backend = {
    check: vi.fn(async (): Promise<UpdateInfo | null> => info()),
    status: vi.fn(async () => status),
    download: vi.fn(() => new Promise<void>((resolve, reject) => (settle = { resolve, reject }))),
    cancel: vi.fn(async () => settle?.reject("cancelled")),
    install: vi.fn(async (_resume: boolean) => {}),
    skip: vi.fn(async (_version: string) => {}),
    onFound: (callback: (info: UpdateInfo) => void) => {
      found = callback;
      return () => (found = null);
    },
    onProgress: (callback: (p: UpdateProgress) => void) => {
      progress = callback;
      return () => (progress = null);
    },
  } satisfies UpdateBackend;
  return {
    backend,
    found: (i: UpdateInfo) => found?.(i),
    progress: (p: UpdateProgress) => progress?.(p),
    finish: () => settle?.resolve(),
    fail: (e: unknown) => settle?.reject(e),
    setStatus: (next: UpdateStatus) => (status = next),
  };
}

function host(playing = true) {
  return {
    toast: vi.fn(),
    playing: vi.fn(() => playing),
    finishTrack: vi.fn(async () => true),
  };
}

async function setup(status: UpdateStatus = NOTHING, playing = true) {
  const f = fake(status);
  const h = host(playing);
  const updates = createUpdates(() => f.backend);
  await updates.attach(h);
  return { f, h, updates };
}

/// An update found and downloaded, ready to install.
async function ready(playing = true) {
  const s = await setup(NOTHING, playing);
  s.f.found(info());
  const download = s.updates.download();
  s.f.finish();
  await download;
  return s;
}

beforeEach(() => vi.clearAllMocks());

describe("update store", () => {
  it("a startup find shows the badge and a toast that opens the review", async () => {
    const { f, h, updates } = await setup();
    expect(updates.badge).toBeNull();
    f.found(info());
    expect(updates.phase).toBe("available");
    expect(updates.badge).toBe("available");
    expect(h.toast).toHaveBeenCalledOnce();
    const [message, action] = h.toast.mock.calls[0];
    expect(message).toBe("OxiTide 1.2.1 is available.");
    expect(action.label).toBe("What's new");
    action.run();
    expect(updates.sheet).toBe("review");
  });

  it("a skipped version stays quiet", async () => {
    const { f, h, updates } = await setup();
    f.found(info({ skipped: true }));
    expect(h.toast).not.toHaveBeenCalled();
    expect(updates.badge).toBeNull();
    expect(updates.phase).toBe("available");
  });

  it("downloads in the background, then offers the restart", async () => {
    const { f, h, updates } = await setup();
    f.found(info());
    updates.openReview();
    const download = updates.download();
    expect(updates.phase).toBe("downloading");
    expect(updates.badge).toBe("downloading");
    expect(updates.fraction).toBeNull();
    f.progress({ downloaded: 5_000_000, total: 10_000_000 });
    expect(updates.fraction).toBe(0.5);
    f.finish();
    await download;
    expect(updates.phase).toBe("ready");
    expect(updates.badge).toBe("ready");
    // The sheet was open: no toast on top of it.
    expect(h.toast).toHaveBeenCalledTimes(1);
  });

  it("a download finishing behind a closed sheet says so", async () => {
    const { f, h, updates } = await setup();
    f.found(info());
    const download = updates.download();
    f.finish();
    await download;
    expect(h.toast).toHaveBeenLastCalledWith("OxiTide 1.2.1 is ready to install.", expect.objectContaining({ label: "Restart" }));
  });

  it("cancel goes back to available without an error", async () => {
    const { f, updates } = await setup();
    f.found(info());
    const download = updates.download();
    updates.cancelDownload();
    await download;
    expect(f.backend.cancel).toHaveBeenCalled();
    expect(updates.phase).toBe("available");
    expect(updates.error).toBe("");
  });

  it("a failed download keeps the offer and shows why", async () => {
    const { f, updates } = await setup();
    f.found(info());
    const download = updates.download();
    f.fail("update: connection reset");
    await download;
    expect(updates.phase).toBe("available");
    expect(updates.error).toContain("connection reset");
  });

  it("Restart now continues playback only when something was playing", async () => {
    const playing = await ready(true);
    await playing.updates.restartNow();
    expect(playing.f.backend.install).toHaveBeenCalledWith(true);

    const paused = await ready(false);
    await paused.updates.restartNow();
    expect(paused.f.backend.install).toHaveBeenCalledWith(false);
  });

  it("a failed install keeps the update ready", async () => {
    const { f, h, updates } = await ready();
    f.backend.install.mockRejectedValueOnce("update: installer failed");
    await updates.restartNow();
    expect(updates.phase).toBe("ready");
    expect(h.toast).toHaveBeenLastCalledWith(expect.stringContaining("installer failed"));
  });

  it("After this track fires once in the track's last seconds", async () => {
    const { f, h, updates } = await ready();
    updates.armAfterTrack();
    expect(updates.phase).toBe("scheduled");
    expect(updates.badge).toBe("scheduled");
    expect(h.toast).toHaveBeenLastCalledWith("OxiTide restarts when this track ends.", expect.objectContaining({ label: "Cancel" }));

    updates.observe(194_000, 200_000, true);
    expect(h.finishTrack).not.toHaveBeenCalled();
    // Paused in the last seconds: still armed, nothing fires.
    updates.observe(196_000, 200_000, false);
    expect(h.finishTrack).not.toHaveBeenCalled();
    updates.observe(196_000, 200_000, true);
    expect(h.finishTrack).toHaveBeenCalledOnce();
    await vi.waitFor(() => expect(f.backend.install).toHaveBeenCalledWith(true));
    updates.observe(197_000, 200_000, true);
    expect(h.finishTrack).toHaveBeenCalledOnce();
  });

  it("After this track waits a crossfade's length earlier", async () => {
    const { h, updates } = await ready();
    updates.armAfterTrack();
    updates.observe(192_000, 200_000, true, 3_000);
    expect(h.finishTrack).toHaveBeenCalledOnce();
  });

  it("At the queue's end the update installs without resuming", async () => {
    const { f, h, updates } = await ready();
    h.finishTrack.mockResolvedValueOnce(false);
    updates.armAfterTrack();
    updates.observe(199_000, 200_000, true);
    await vi.waitFor(() => expect(f.backend.install).toHaveBeenCalledWith(false));
  });

  it("disarming goes back to ready", async () => {
    const { h, updates } = await ready();
    updates.armAfterTrack();
    updates.disarm();
    expect(updates.phase).toBe("ready");
    updates.observe(199_000, 200_000, true);
    expect(h.finishTrack).not.toHaveBeenCalled();
  });

  it("skip hides the badge, closes the sheet and says where it went", async () => {
    const { f, h, updates } = await setup();
    f.found(info());
    updates.openReview();
    await updates.skip();
    expect(f.backend.skip).toHaveBeenCalledWith("1.2.1");
    expect(updates.badge).toBeNull();
    expect(updates.sheet).toBeNull();
    expect(h.toast).toHaveBeenLastCalledWith("You won't be reminded about 1.2.1. It stays in Settings → Updates.");
  });

  it("a manual check reports an up-to-date build or a failure", async () => {
    const { f, updates } = await setup();
    f.backend.check.mockResolvedValueOnce(null);
    await updates.check();
    expect(updates.phase).toBe("current");
    f.backend.check.mockRejectedValueOnce("update: offline");
    await updates.check();
    expect(updates.phase).toBe("idle");
    expect(updates.error).toContain("offline");
  });

  it("a manual check takes the phase from the backend", async () => {
    const { f, updates } = await setup();
    f.setStatus({ update: info(), phase: "ready", progress: null });
    await updates.check();
    expect(updates.phase).toBe("ready");
  });

  describe("after a page reload", () => {
    beforeEach(() => vi.useFakeTimers());
    afterEach(() => vi.useRealTimers());

    it("picks up a found update and follows a running download", async () => {
      const progress = { downloaded: 1, total: 4 };
      const { f, updates } = await setup({ update: info(), phase: "downloading", progress });
      expect(updates.phase).toBe("downloading");
      expect(updates.fraction).toBe(0.25);
      f.setStatus({ update: info(), phase: "ready", progress: null });
      await vi.advanceTimersByTimeAsync(1000);
      expect(updates.phase).toBe("ready");
    });
  });

  describe("What's new", () => {
    it("a toast after an update within a major opens the bundled notes", async () => {
      mocks.api.getWhatsNew.mockResolvedValueOnce({ mode: "toast", since: "1.1.14", current: "1.1.16" });
      const { h, updates } = await setup();
      await updates.announceWhatsNew();
      expect(mocks.api.markNotesSeen).toHaveBeenCalledOnce();
      const [message, action] = h.toast.mock.calls[0];
      expect(message).toBe("Updated to OxiTide 1.1.16.");
      action.run();
      expect(updates.sheet).toBe("whatsnew");
      expect(updates.whatsNew?.entries.map((e) => e.version)).toEqual(["1.1.16", "1.1.15"]);
      expect(updates.whatsNew?.major).toBe(false);
    });

    it("a new major opens the sheet by itself", async () => {
      mocks.api.getWhatsNew.mockResolvedValueOnce({ mode: "sheet", since: null, current: "1.1.16" });
      const { h, updates } = await setup();
      await updates.announceWhatsNew();
      expect(h.toast).not.toHaveBeenCalled();
      expect(updates.sheet).toBe("whatsnew");
      expect(updates.whatsNew?.major).toBe(true);
    });

    it("nothing to announce does nothing", async () => {
      mocks.api.getWhatsNew.mockResolvedValueOnce(null);
      const { h, updates } = await setup();
      await updates.announceWhatsNew();
      expect(h.toast).not.toHaveBeenCalled();
      expect(updates.sheet).toBeNull();
      expect(mocks.api.markNotesSeen).not.toHaveBeenCalled();
    });
  });
});
