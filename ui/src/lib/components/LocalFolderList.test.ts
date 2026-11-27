// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import type { LocalRootDto } from "../api";
import LocalFolderList from "./LocalFolderList.svelte";

afterEach(() => cleanup());

function root(overrides: Partial<LocalRootDto> = {}): LocalRootDto {
  return {
    id: "root-1",
    path: "E:\\Music",
    volume_label: "Music drive",
    badge: "usb",
    available: true,
    track_count: 12,
    volume_id: "win-guid:Volume{1}",
    drive_markable: false,
    drive_marked: false,
    ...overrides,
  };
}

describe("the Local folder list", () => {
  // Onboarding renders the list without `detailed`: its output must not change.
  it("shows the name and badge only, unless it is detailed", () => {
    render(LocalFolderList, { props: { roots: [root({ available: false })] } });
    expect(screen.getByText("Music drive")).toBeTruthy();
    expect(screen.getByText("USB drive")).toBeTruthy();
    expect(screen.queryByText("Not connected")).toBeNull();
    expect(screen.queryByText("12 tracks")).toBeNull();
  });

  it("shows a missing folder as not connected, with its track count, when detailed", () => {
    render(LocalFolderList, { props: { roots: [root({ available: false })], detailed: true } });
    expect(screen.getByText("Not connected")).toBeTruthy();
    expect(screen.getByText("12 tracks")).toBeTruthy();
  });

  it("shows a connected folder without the not-connected badge", () => {
    render(LocalFolderList, { props: { roots: [root({ track_count: 1 })], detailed: true } });
    expect(screen.queryByText("Not connected")).toBeNull();
    expect(screen.getByText("1 track")).toBeTruthy();
  });

  it("says so when there are no folders", () => {
    render(LocalFolderList, { props: { roots: [] } });
    expect(screen.getByText("No folders yet. Add one to start.")).toBeTruthy();
  });
});

describe("the drive switch (T51)", () => {
  const switchFor = (name: string) => screen.queryByRole("checkbox", { name: `Analyse ${name} while music plays from its drive` });

  it("is offered for a connected external disk that seeks or does not say it is an SSD, with why", () => {
    render(LocalFolderList, {
      props: { roots: [root({ drive_markable: true })], detailed: true, onMarkDrive: vi.fn() },
    });
    expect(switchFor("Music drive")).toBeTruthy();
    expect(screen.getByText("Analyse while music plays from this drive")).toBeTruthy();
    expect(screen.getByText(/doesn't say it's an SSD/)).toBeTruthy();
    expect((switchFor("Music drive") as HTMLInputElement).checked).toBe(false);
  });

  it("shows the mark as set", () => {
    render(LocalFolderList, {
      props: { roots: [root({ drive_markable: true, drive_marked: true })], detailed: true, onMarkDrive: vi.fn() },
    });
    expect((switchFor("Music drive") as HTMLInputElement).checked).toBe(true);
  });

  it.each([
    ["an SSD that says so, a card or an internal drive", { drive_markable: false }],
    ["a drive that is away (its mark is kept)", { drive_markable: true, drive_marked: true, available: false }],
  ])("is not offered for %s", (_, patch) => {
    render(LocalFolderList, { props: { roots: [root(patch)], detailed: true, onMarkDrive: vi.fn() } });
    expect(switchFor("Music drive")).toBeNull();
    expect(document.querySelector("[data-drive-mark]")).toBeNull();
  });

  it("is not offered without a handler or outside the detailed list (onboarding)", () => {
    render(LocalFolderList, { props: { roots: [root({ drive_markable: true })], detailed: true } });
    expect(switchFor("Music drive")).toBeNull();
    cleanup();
    render(LocalFolderList, { props: { roots: [root({ drive_markable: true })], onMarkDrive: vi.fn() } });
    expect(switchFor("Music drive")).toBeNull();
  });

  it("hands the folder and the new state to the handler", async () => {
    const onMarkDrive = vi.fn();
    const folder = root({ drive_markable: true });
    render(LocalFolderList, { props: { roots: [folder], detailed: true, onMarkDrive } });
    await fireEvent.click(switchFor("Music drive") as HTMLElement);
    expect(onMarkDrive).toHaveBeenCalledWith(folder, true);
  });
});
