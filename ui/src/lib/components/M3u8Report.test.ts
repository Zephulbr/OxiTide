// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import type { M3u8ImportMiss, M3u8ImportReport, OxitidePlaylist } from "../api";
import { t } from "../i18n.svelte";
import { createM3u8Transfer, MISSES_SHOWN } from "../m3u8Transfer.svelte";
import type { PlaylistRef } from "../refs";
import M3u8Report from "./M3u8Report.svelte";

const ID: PlaylistRef = "oxitide:11111111-1111-4111-8111-111111111111";

function playlist(): OxitidePlaylist {
  return { id: ID, name: "Road trip", description: "", created_at: 1, updated_at: 1, count: 2, covers: [] };
}

function miss(line: number, overrides: Partial<M3u8ImportMiss> = {}): M3u8ImportMiss {
  return { line, label: null, text: `missing/${line}.flac`, reason: "not_found", ...overrides };
}

/// A transfer that has already imported `report`, and the dialog over it.
async function open(report: M3u8ImportReport) {
  const deps = {
    importFile: vi.fn(async () => report),
    exportFile: vi.fn(async () => null),
    copy: vi.fn(async () => true),
    apply: vi.fn(),
  };
  const toasts = { show: vi.fn(), toasts: [], dismiss: vi.fn() };
  const transfer = createM3u8Transfer({ toasts, open: vi.fn() }, deps);
  render(M3u8Report, { transfer });
  expect(screen.queryByRole("dialog")).toBeNull();
  await transfer.importPlaylist();
  await screen.findByRole("dialog");
  return { transfer, deps, toasts };
}

afterEach(() => cleanup());

describe("the M3U8 import report", () => {
  it("says how many entries were added and lists the rest with a reason each", async () => {
    await open({
      playlist: playlist(),
      added: 2,
      total: 5,
      misses: [
        miss(4, { label: "Artist - Song", text: "D:\\Gone\\song.flac" }),
        miss(7, { text: "http://example.com/a.mp3", reason: "remote" }),
        miss(9, { reason: "not_in_library" }),
      ],
    });

    const dialog = screen.getByRole("dialog", { name: t("m3u8.report.title") });
    expect(within(dialog).getByText(t("m3u8.report.summary", { name: "Road trip", added: 2, total: 5 }))).toBeTruthy();
    expect(within(dialog).getByText(t("m3u8.report.listLabel", { count: 3 }))).toBeTruthy();
    const rows = within(dialog).getAllByRole("listitem");
    expect(rows).toHaveLength(3);
    // A labelled line shows its label and, under it, the path.
    expect(rows[0].textContent).toContain(t("m3u8.report.line", { line: 4 }));
    expect(rows[0].textContent).toContain("Artist - Song");
    expect(rows[0].textContent).toContain("D:\\Gone\\song.flac");
    expect(rows[0].textContent).toContain(t("m3u8.reason.notFound"));
    expect(rows[1].textContent).toContain("http://example.com/a.mp3");
    expect(rows[1].textContent).toContain(t("m3u8.reason.remote"));
    expect(rows[2].textContent).toContain(t("m3u8.reason.notInLibrary"));
  });

  it("says no playlist was made when nothing matched", async () => {
    await open({ playlist: null, added: 0, total: 2, misses: [miss(1), miss(2)] });
    expect(screen.getByText(t("m3u8.report.none", { total: 2 }))).toBeTruthy();
  });

  it("lists 200 lines and counts the rest", async () => {
    const total = MISSES_SHOWN + 30;
    await open({
      playlist: playlist(),
      added: 1,
      total: total + 1,
      misses: Array.from({ length: total }, (_, index) => miss(index + 1)),
    });
    expect(screen.getAllByRole("listitem")).toHaveLength(MISSES_SHOWN);
    expect(screen.getByText(t("m3u8.report.more", { count: 30 }))).toBeTruthy();
  });

  it("copies the whole list from its button, and closes", async () => {
    const { transfer, deps, toasts } = await open({
      playlist: playlist(),
      added: 1,
      total: 3,
      misses: [miss(2), miss(3)],
    });
    await fireEvent.click(screen.getByRole("button", { name: t("m3u8.report.copy") }));
    await waitFor(() => expect(deps.copy).toHaveBeenCalledWith("2: missing/2.flac\n3: missing/3.flac"));
    expect(toasts.show).toHaveBeenCalledWith(t("m3u8.report.copied"), { severity: "success" });

    // The footer's Close, not the title bar's cross.
    const buttons = screen.getAllByRole("button", { name: t("common.close") });
    await fireEvent.click(buttons[buttons.length - 1]);
    expect(transfer.report).toBeNull();
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });
});
