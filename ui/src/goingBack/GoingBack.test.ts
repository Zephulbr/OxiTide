// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import type { GoingBack as Found } from "../lib/api";

const mocks = vi.hoisted(() => ({
  api: {
    getGoingBack: vi.fn(),
    goingBackApply: vi.fn(),
    goingBackQuit: vi.fn(async () => {}),
  },
}));

vi.mock("../lib/api", () => ({ api: mocks.api }));

import GoingBack from "./GoingBack.svelte";

const CONVERTED: Found = {
  // A day apart from the copy, so the tests see which date the window shows.
  converted_at: "2026-12-03T09:31:00Z",
  fresh: false,
  has_backup: true,
  backup_at: "2026-12-02T09:30:00Z",
  resume: null,
  error: null,
};

function show(found: Partial<Found> = {}) {
  mocks.api.getGoingBack.mockResolvedValue({ ...CONVERTED, ...found });
  render(GoingBack);
}

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("going back", () => {
  it("offers the 1.x copy, dated once, with no way to just carry on", async () => {
    show();
    expect(await screen.findByRole("heading", { name: "OxiTide 2.0 converted your data" })).toBeTruthy();
    expect(screen.getByText(/converted your data to a new format/).textContent).not.toMatch(/\d{4}/);
    // The copy's date, bold, in the question; the conversion's date is not shown.
    expect(screen.getAllByText("December 2, 2026", { selector: "p b" })).toHaveLength(1);
    expect(screen.getByText(/latest compatible data found is from/).textContent).toContain("December 2, 2026");
    expect(screen.queryByText(/December 3, 2026/)).toBeNull();
    expect(screen.getByText("Your settings, history and queue are restored.")).toBeTruthy();
    expect(screen.getByText("Your OxiTide 2.0 data is kept as it is.")).toBeTruthy();
    const names = screen.getAllByRole("button").map((b) => b.textContent?.trim());
    expect(names).toEqual(["Quit", "Restore my data"]);
    await waitFor(() => expect(document.activeElement?.textContent?.trim()).toBe("Restore my data"));
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(mocks.api.goingBackQuit).not.toHaveBeenCalled();
    expect(mocks.api.goingBackApply).not.toHaveBeenCalled();
  });

  it("restores, busy until the app restarts", async () => {
    mocks.api.goingBackApply.mockReturnValue(new Promise(() => {}));
    show();
    await fireEvent.click(await screen.findByRole("button", { name: "Restore my data" }));
    expect(mocks.api.goingBackApply).toHaveBeenCalledWith("put_back");
    expect(screen.getByRole("status").textContent).toContain("Restoring your data");
    for (const button of screen.getAllByRole("button")) expect((button as HTMLButtonElement).disabled).toBe(true);
  });

  it("starts fresh without a copy", async () => {
    mocks.api.goingBackApply.mockResolvedValue(undefined);
    show({ has_backup: false, backup_at: null });
    await fireEvent.click(await screen.findByRole("button", { name: "Start fresh" }));
    expect(mocks.api.goingBackApply).toHaveBeenCalledWith("start_fresh");
    expect(screen.getByText("No compatible data was found, so OxiTide starts fresh.")).toBeTruthy();
    expect(screen.getByText("Your TIDAL favorites and playlists aren't affected.")).toBeTruthy();
    expect(screen.queryByText(/latest compatible data/)).toBeNull();
  });

  it("names 2.0's own start, and a copy with an unreadable date", async () => {
    show({ fresh: true, has_backup: false, backup_at: null });
    expect(await screen.findByRole("heading", { name: "OxiTide 2.0 was used here" })).toBeTruthy();
    expect(screen.getByText(/saved its own data here, in a new format/)).toBeTruthy();
    expect(screen.queryByText(/No compatible data was found/)).toBeNull();
    cleanup();
    show({ backup_at: null });
    expect(await screen.findByText(/Compatible data from before the conversion was found/)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Restore my data" })).toBeTruthy();
  });

  it("shows a failure with its reason and tries again", async () => {
    mocks.api.goingBackApply.mockRejectedValueOnce("config.toml: Access is denied. (os error 5)");
    show();
    await fireEvent.click(await screen.findByRole("button", { name: "Restore my data" }));
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("Nothing is lost");
    expect(alert.textContent).toContain("Access is denied");
    mocks.api.goingBackApply.mockReturnValue(new Promise(() => {}));
    await fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(mocks.api.goingBackApply).toHaveBeenLastCalledWith("put_back");
  });

  it("finishes an interrupted choice only", async () => {
    mocks.api.goingBackApply.mockReturnValue(new Promise(() => {}));
    show({ resume: "start_fresh", error: "local.db: in use" });
    expect(await screen.findByRole("heading", { name: "Going back didn't finish" })).toBeTruthy();
    expect(screen.getByText("OxiTide closed before it finished starting fresh.")).toBeTruthy();
    expect(screen.getByRole("alert").textContent).toContain("local.db: in use");
    await fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(mocks.api.goingBackApply).toHaveBeenCalledWith("start_fresh");
  });

  it("quits", async () => {
    show();
    await fireEvent.click(await screen.findByRole("button", { name: "Quit" }));
    expect(mocks.api.goingBackQuit).toHaveBeenCalled();
  });
});
