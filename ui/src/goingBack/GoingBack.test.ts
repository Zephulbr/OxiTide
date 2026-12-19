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
  converted_at: "2026-12-02T09:31:00Z",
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
  it("offers the 1.x copy, dated, with no way to just carry on", async () => {
    show();
    expect(await screen.findByRole("heading", { name: "OxiTide 2.0 has converted this data" })).toBeTruthy();
    expect(screen.getByText("December 2, 2026", { selector: "p b" })).toBeTruthy();
    expect(screen.getByText(/come back as they were on/).textContent).toContain("December 2, 2026");
    expect(screen.getByText(/set aside as it is/)).toBeTruthy();
    const names = screen.getAllByRole("button").map((b) => b.textContent?.trim());
    expect(names).toEqual(["Quit", "Put back my 1.x data"]);
    await waitFor(() => expect(document.activeElement?.textContent?.trim()).toBe("Put back my 1.x data"));
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(mocks.api.goingBackQuit).not.toHaveBeenCalled();
    expect(mocks.api.goingBackApply).not.toHaveBeenCalled();
  });

  it("puts back, busy until the app restarts", async () => {
    mocks.api.goingBackApply.mockReturnValue(new Promise(() => {}));
    show();
    await fireEvent.click(await screen.findByRole("button", { name: "Put back my 1.x data" }));
    expect(mocks.api.goingBackApply).toHaveBeenCalledWith("put_back");
    expect(screen.getByRole("status").textContent).toContain("Putting your 1.x data back");
    for (const button of screen.getAllByRole("button")) expect((button as HTMLButtonElement).disabled).toBe(true);
  });

  it("starts fresh without a copy", async () => {
    mocks.api.goingBackApply.mockResolvedValue(undefined);
    show({ has_backup: false, backup_at: null });
    await fireEvent.click(await screen.findByRole("button", { name: "Start fresh" }));
    expect(mocks.api.goingBackApply).toHaveBeenCalledWith("start_fresh");
    expect(screen.getByText("No copy of your 1.x data was found.")).toBeTruthy();
    expect(screen.getByText(/favorites and playlists are on TIDAL/)).toBeTruthy();
  });

  it("names 2.0's own start and an unreadable date", async () => {
    show({ fresh: true, has_backup: false, backup_at: null });
    expect(await screen.findByRole("heading", { name: "OxiTide 2.0 has saved its data here" })).toBeTruthy();
    expect(screen.queryByText("No copy of your 1.x data was found.")).toBeNull();
    cleanup();
    show({ converted_at: null });
    expect(await screen.findByText(/may have moved your data/)).toBeTruthy();
  });

  it("shows a failure with its reason and tries again", async () => {
    mocks.api.goingBackApply.mockRejectedValueOnce("config.toml: Access is denied. (os error 5)");
    show();
    await fireEvent.click(await screen.findByRole("button", { name: "Put back my 1.x data" }));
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
    expect(screen.getByText(/finished setting your 2.0 data aside/)).toBeTruthy();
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
