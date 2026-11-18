// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render, screen } from "@testing-library/svelte";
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
