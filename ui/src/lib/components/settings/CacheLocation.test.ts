// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";

const { setCacheDir, pickCacheDir } = vi.hoisted(() => ({
  setCacheDir: vi.fn(),
  pickCacheDir: vi.fn(),
}));
vi.mock("../../api", () => ({ api: { setCacheDir, pickCacheDir } }));

import type { CacheStatus } from "../../api";
import CacheLocation from "./CacheLocation.svelte";

function status(patch: Partial<CacheStatus> = {}): CacheStatus {
  return {
    dir: "C:\\Users\\me\\AppData\\Roaming\\OxiTide\\config\\cache",
    used_bytes: 0,
    pending_bytes: 0,
    max_bytes: 0,
    usable: true,
    configured_dir: "",
    restart_pending: false,
    ...patch,
  };
}

afterEach(cleanup);
beforeEach(() => {
  setCacheDir.mockReset();
  pickCacheDir.mockReset();
});

describe("CacheLocation", () => {
  it("shows the folder in use, with no way back to a default it already uses", () => {
    render(CacheLocation, { status: status(), onsaved: () => {} });
    expect(screen.getByText(status().dir)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Change" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Use default" })).toBeNull();
  });

  it("saves a typed folder and asks for a fresh status", async () => {
    setCacheDir.mockResolvedValue(undefined);
    const onsaved = vi.fn();
    render(CacheLocation, { status: status(), onsaved });
    await fireEvent.click(screen.getByRole("button", { name: "Change" }));
    const field = screen.getByRole("textbox", { name: "Cache folder" }) as HTMLInputElement;
    expect(field.value).toBe(status().dir);
    await fireEvent.input(field, { target: { value: "D:\\Music\\Cache" } });
    await fireEvent.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(onsaved).toHaveBeenCalledTimes(1));
    expect(setCacheDir).toHaveBeenCalledWith("D:\\Music\\Cache");
    expect(screen.queryByRole("textbox")).toBeNull();
  });

  it("words the backend's refusals and keeps the field open", async () => {
    setCacheDir.mockRejectedValueOnce("relative").mockRejectedValueOnce("unusable");
    const onsaved = vi.fn();
    render(CacheLocation, { status: status(), onsaved });
    await fireEvent.click(screen.getByRole("button", { name: "Change" }));
    const field = screen.getByRole("textbox", { name: "Cache folder" });
    await fireEvent.input(field, { target: { value: "cache" } });
    await fireEvent.click(screen.getByRole("button", { name: "Apply" }));
    expect((await screen.findByRole("alert")).textContent).toContain("full path");
    await fireEvent.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(screen.getByRole("alert").textContent).toContain("can't create"));
    expect(onsaved).not.toHaveBeenCalled();
    expect(screen.getByRole("textbox")).toBeTruthy();
  });

  it("does not send an empty folder", async () => {
    render(CacheLocation, { status: status(), onsaved: () => {} });
    await fireEvent.click(screen.getByRole("button", { name: "Change" }));
    await fireEvent.input(screen.getByRole("textbox"), { target: { value: "  " } });
    await fireEvent.click(screen.getByRole("button", { name: "Apply" }));
    expect(screen.getByRole("alert").textContent).toContain("Use default");
    expect(setCacheDir).not.toHaveBeenCalled();
  });

  it("offers the default back and says a change waits for a restart", async () => {
    setCacheDir.mockResolvedValue(undefined);
    const onsaved = vi.fn();
    render(CacheLocation, {
      status: status({ configured_dir: "D:\\Music\\Cache", restart_pending: true }),
      onsaved,
    });
    expect(screen.getByText(/moves to D:\\Music\\Cache the next time/)).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Use default" }));
    await waitFor(() => expect(onsaved).toHaveBeenCalled());
    expect(setCacheDir).toHaveBeenCalledWith("");
  });

  it("saves a folder chosen in the picker", async () => {
    pickCacheDir.mockResolvedValue("E:\\OxiTide cache");
    setCacheDir.mockResolvedValue(undefined);
    const onsaved = vi.fn();
    render(CacheLocation, { status: status(), onsaved });
    await fireEvent.click(screen.getByRole("button", { name: "Browse…" }));
    await waitFor(() => expect(onsaved).toHaveBeenCalledTimes(1));
    expect(setCacheDir).toHaveBeenCalledWith("E:\\OxiTide cache");
  });

  it("changes nothing when the picker is cancelled", async () => {
    pickCacheDir.mockResolvedValue(null);
    const onsaved = vi.fn();
    render(CacheLocation, { status: status(), onsaved });
    await fireEvent.click(screen.getByRole("button", { name: "Browse…" }));
    await waitFor(() => expect(pickCacheDir).toHaveBeenCalled());
    expect(setCacheDir).not.toHaveBeenCalled();
    expect(onsaved).not.toHaveBeenCalled();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("words a refusal of the picked folder", async () => {
    pickCacheDir.mockResolvedValue("C:\\Windows\\System32");
    setCacheDir.mockRejectedValue("unusable");
    render(CacheLocation, { status: status(), onsaved: () => {} });
    await fireEvent.click(screen.getByRole("button", { name: "Browse…" }));
    expect((await screen.findByRole("alert")).textContent).toContain("can't create");
  });

  it("names the default folder when going back to it waits for a restart", () => {
    render(CacheLocation, { status: status({ restart_pending: true }), onsaved: () => {} });
    expect(screen.getByText(/back to its default folder/)).toBeTruthy();
  });
});
