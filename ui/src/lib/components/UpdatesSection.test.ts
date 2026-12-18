// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import type { UpdateInfo, UpdateSupport } from "../api";

const mocks = vi.hoisted(() => ({
  api: {
    getUpdateSupport: vi.fn(),
    setUpdateCheckOnStart: vi.fn(async () => {}),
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
import UpdatesSection from "./UpdatesSection.svelte";

function support(patch: Partial<UpdateSupport> = {}): UpdateSupport {
  return { supported: true, reason: null, current_version: "1.2.0", check_on_start: true, ...patch };
}

function info(patch: Partial<UpdateInfo> = {}): UpdateInfo {
  return { version: "1.2.1", current_version: "1.2.0", notes: null, date: null, changelog: [], skipped: false, ...patch };
}

async function mount(check: () => Promise<UpdateInfo | null> = async () => null, supportPatch: Partial<UpdateSupport> = {}) {
  mocks.api.getUpdateSupport.mockResolvedValue(support(supportPatch));
  let found: ((info: UpdateInfo) => void) | null = null;
  const backend: UpdateBackend = {
    check: vi.fn(check),
    status: vi.fn(async () => ({ update: null, phase: null, progress: null })),
    download: vi.fn(() => new Promise<void>(() => {})),
    cancel: vi.fn(async () => {}),
    install: vi.fn(async () => {}),
    skip: vi.fn(async () => {}),
    onFound: (callback) => {
      found = callback;
      return () => {};
    },
    onProgress: () => () => {},
  };
  const updates = createUpdates(() => backend);
  await updates.attach({ toast: vi.fn(), playing: () => false, finishTrack: async () => false });
  render(UpdatesSection, { updates });
  return { updates, backend, found: (i: UpdateInfo) => found?.(i) };
}

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("Settings → Updates", () => {
  it("reports an up-to-date build", async () => {
    await mount();
    expect(await screen.findByText("OxiTide 1.2.0")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Check for updates" }));
    expect(await screen.findByText("You are on the latest version.")).toBeTruthy();
  });

  it("offers a found release and opens it in the review sheet", async () => {
    const { updates, found } = await mount();
    found(info());
    expect(await screen.findByText("Version 1.2.1 is available.")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Review update" }));
    expect(updates.sheet).toBe("review");
  });

  it("a skipped release can still be reviewed", async () => {
    const { found } = await mount();
    found(info({ skipped: true }));
    expect(await screen.findByText("You skipped version 1.2.1.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Review update" })).toBeTruthy();
  });

  it("opens every release's notes", async () => {
    const { updates } = await mount();
    await fireEvent.click(await screen.findByRole("button", { name: "Release notes" }));
    expect(updates.sheet).toBe("history");
  });

  it("explains an unsupported install but keeps the release notes", async () => {
    await mount(undefined, { supported: false, reason: "Updates are managed by your package manager for this install." });
    expect(await screen.findByText(/package manager/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Check for updates" })).toBeNull();
    expect(screen.queryByRole("checkbox")).toBeNull();
    expect(screen.getByRole("button", { name: "Release notes" })).toBeTruthy();
  });

  it("shows a failed check and stays usable", async () => {
    await mount(async () => {
      throw "update: could not reach the server";
    });
    await fireEvent.click(await screen.findByRole("button", { name: "Check for updates" }));
    expect((await screen.findByRole("alert")).textContent).toContain("could not reach the server");
    expect(screen.getByRole("button", { name: "Check for updates" })).toBeTruthy();
  });

  it("saves the startup-check toggle and reverts on failure", async () => {
    await mount();
    const box = (await screen.findByRole("checkbox")) as HTMLInputElement;
    expect(box.checked).toBe(true);
    await fireEvent.click(box);
    expect(mocks.api.setUpdateCheckOnStart).toHaveBeenCalledWith(false);
    mocks.api.setUpdateCheckOnStart.mockRejectedValueOnce("disk full");
    await fireEvent.click(box);
    await waitFor(() => expect(screen.getByRole("alert").textContent).toContain("disk full"));
  });
});
