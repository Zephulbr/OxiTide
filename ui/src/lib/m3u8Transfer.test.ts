import { describe, expect, it, vi } from "vitest";
import type { M3u8ExportReport, M3u8ImportMiss, M3u8ImportReport, OxitidePlaylist } from "./api";
import { t } from "./i18n.svelte";
import { createM3u8Transfer, MISSES_SHOWN, missesText, type M3u8Deps } from "./m3u8Transfer.svelte";
import type { PlaylistRef } from "./refs";

const ID: PlaylistRef = "oxitide:11111111-1111-4111-8111-111111111111";

function playlist(count = 3): OxitidePlaylist {
  return { id: ID, name: "Road trip", description: "", created_at: 1, updated_at: 1, count, covers: [] };
}

function miss(line: number, overrides: Partial<M3u8ImportMiss> = {}): M3u8ImportMiss {
  return { line, label: null, text: `missing/${line}.flac`, reason: "not_found", ...overrides };
}

function misses(count: number): M3u8ImportMiss[] {
  return Array.from({ length: count }, (_, index) => miss(index + 1));
}

function report(overrides: Partial<M3u8ImportReport> = {}): M3u8ImportReport {
  return { playlist: playlist(), added: 3, total: 3, misses: [], ...overrides };
}

function setup(answer: { imported?: M3u8ImportReport | null; exported?: M3u8ExportReport | null } = {}) {
  const deps = {
    importFile: vi.fn(async () => answer.imported ?? null),
    exportFile: vi.fn(async () => answer.exported ?? null),
    copy: vi.fn(async (_text: string) => true),
    apply: vi.fn(),
  } satisfies M3u8Deps;
  const host = { toasts: { show: vi.fn(), toasts: [], dismiss: vi.fn() }, open: vi.fn() };
  return { deps, host, transfer: createM3u8Transfer(host, deps) };
}

describe("importing a playlist file", () => {
  it("puts the playlist in the store, opens it and only says so when nothing was missed", async () => {
    const { transfer, deps, host } = setup({ imported: report() });
    await transfer.importPlaylist();

    expect(deps.apply).toHaveBeenCalledWith(playlist());
    expect(host.open).toHaveBeenCalledWith(ID);
    expect(host.toasts.show).toHaveBeenCalledWith(t("m3u8.imported", { name: "Road trip", count: 3 }), {
      severity: "success",
    });
    expect(transfer.report).toBeNull();
    expect(transfer.busy).toBe(false);
  });

  it("keeps the report for the dialog when lines were missed, and still opens the playlist", async () => {
    const done = report({ added: 2, total: 4, misses: misses(2) });
    const { transfer, deps, host } = setup({ imported: done });
    await transfer.importPlaylist();

    expect(transfer.report).toEqual(done);
    expect(deps.apply).toHaveBeenCalledWith(playlist());
    expect(host.open).toHaveBeenCalledWith(ID);
    expect(host.toasts.show).not.toHaveBeenCalled();
    transfer.closeReport();
    expect(transfer.report).toBeNull();
  });

  it("shows the report, and opens nothing, when no entry matched", async () => {
    const done = report({ playlist: null, added: 0, total: 2, misses: misses(2) });
    const { transfer, deps, host } = setup({ imported: done });
    await transfer.importPlaylist();

    expect(transfer.report).toEqual(done);
    expect(deps.apply).not.toHaveBeenCalled();
    expect(host.open).not.toHaveBeenCalled();
  });

  it("does nothing when the dialog is cancelled", async () => {
    const { transfer, deps, host } = setup({ imported: null });
    await transfer.importPlaylist();

    expect(transfer.report).toBeNull();
    expect(deps.apply).not.toHaveBeenCalled();
    expect(host.toasts.show).not.toHaveBeenCalled();
    expect(transfer.busy).toBe(false);
  });

  it("shows the backend's refusal as a toast and is free again", async () => {
    const { transfer, deps, host } = setup();
    deps.importFile.mockRejectedValue("that playlist file lists more than 20000 entries");
    await transfer.importPlaylist();

    expect(host.toasts.show).toHaveBeenCalledWith("that playlist file lists more than 20000 entries", {
      severity: "error",
    });
    expect(transfer.report).toBeNull();
    expect(transfer.busy).toBe(false);
  });

  it("runs one import at a time", async () => {
    const { transfer, deps } = setup({ imported: report() });
    let release: (value: M3u8ImportReport | null) => void = () => {};
    deps.importFile.mockImplementation(() => new Promise((resolve) => (release = resolve)));
    const first = transfer.importPlaylist();
    expect(transfer.busy).toBe(true);
    await transfer.importPlaylist();
    expect(deps.importFile).toHaveBeenCalledTimes(1);
    release(null);
    await first;
    expect(transfer.busy).toBe(false);
  });

  it("lists the first 200 misses and counts the rest, but copies every one", async () => {
    const total = MISSES_SHOWN + 25;
    const { transfer, deps, host } = setup({ imported: report({ added: 1, total: total + 1, misses: misses(total) }) });
    await transfer.importPlaylist();

    expect(transfer.shown).toHaveLength(MISSES_SHOWN);
    expect(transfer.shown[0].line).toBe(1);
    expect(transfer.hidden).toBe(25);

    await transfer.copyMisses();
    const copied = deps.copy.mock.calls[0][0];
    expect(copied.split("\n")).toHaveLength(total);
    expect(copied.split("\n")[total - 1]).toBe(`${total}: missing/${total}.flac`);
    expect(host.toasts.show).toHaveBeenLastCalledWith(t("m3u8.report.copied"), { severity: "success" });

    deps.copy.mockResolvedValue(false);
    await transfer.copyMisses();
    expect(host.toasts.show).toHaveBeenLastCalledWith(t("m3u8.report.copyFailed"), { severity: "error" });
  });

  it("copies the label in brackets after the line, in file order", () => {
    expect(
      missesText([miss(4, { label: "Artist - Title", text: "C:\\Music\\a.flac" }), miss(9, { text: "http://x/y.mp3" })]),
    ).toBe("4: C:\\Music\\a.flac [Artist - Title]\n9: http://x/y.mp3");
  });
});

describe("exporting a playlist", () => {
  it("names the file and how many entries became comments", async () => {
    const { transfer, deps, host } = setup({ exported: { file_name: "Road trip.m3u8", files: 5, comments: 2 } });
    await transfer.exportPlaylist(ID);

    expect(deps.exportFile).toHaveBeenCalledWith(ID);
    expect(host.toasts.show).toHaveBeenCalledWith(t("m3u8.exported", { file: "Road trip.m3u8", comments: 2 }), {
      severity: "success",
    });
  });

  it("says nothing when the dialog is cancelled, and shows a refusal as a toast", async () => {
    const { transfer, deps, host } = setup({ exported: null });
    await transfer.exportPlaylist(ID);
    expect(host.toasts.show).not.toHaveBeenCalled();

    deps.exportFile.mockRejectedValue("the playlist file could not be written");
    await transfer.exportPlaylist(ID);
    expect(host.toasts.show).toHaveBeenCalledWith("the playlist file could not be written", { severity: "error" });
    expect(transfer.busy).toBe(false);
  });
});
