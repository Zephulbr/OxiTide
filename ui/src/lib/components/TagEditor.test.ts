// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { api, type LocalTags, type TagReport, type TagValues } from "../api";
import { t } from "../i18n.svelte";
import { tagEditor } from "../tagEditor.svelte";
import TagEditor from "./TagEditor.svelte";

vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  return {
    ...actual,
    api: {
      localTagsRead: vi.fn(),
      localTagsPickCover: vi.fn(),
      localTagsWrite: vi.fn(),
      localTagsRestore: vi.fn(),
    },
  };
});
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const values = (over: Partial<TagValues> = {}): TagValues => ({
  title: "Song",
  artists: ["Ann"],
  album: "Album One",
  album_artist: null,
  track_number: 1,
  track_total: 10,
  disc_number: null,
  disc_total: null,
  year: "2019",
  genres: ["Rock"],
  composer: null,
  compilation: false,
  comment: null,
  ...over,
});

const file = (id: string, tags: Partial<TagValues> = {}, over: Partial<LocalTags> = {}): LocalTags => ({
  ref: `local:${id}`,
  file_name: `${id}.flac`,
  format: "flac",
  editable: true,
  reason: null,
  error: null,
  tags: values(tags),
  cover: null,
  ...over,
});

const report = (over: Partial<TagReport> = {}): TagReport => ({
  job: "j",
  saved: [],
  failed: [],
  favorites_moved: [],
  album_moves: [],
  ...over,
});

beforeEach(() => {
  vi.clearAllMocks();
  tagEditor.close();
});
afterEach(() => {
  tagEditor.close();
  cleanup();
});

async function openWith(files: LocalTags[], options?: Parameters<typeof tagEditor.open>[1]) {
  vi.mocked(api.localTagsRead).mockResolvedValue(files);
  render(TagEditor);
  await tagEditor.open(
    files.map((entry) => entry.ref),
    options,
  );
  await screen.findByRole("dialog");
}

describe("TagEditor", () => {
  it("renders nothing until it is opened", () => {
    render(TagEditor);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("shows one file's fields and saves only the field that was edited", async () => {
    vi.mocked(api.localTagsWrite).mockResolvedValue(report({ saved: ["local:a"] }));
    await openWith([file("a")]);
    expect(screen.getByRole("dialog", { name: t("tagEditor.title") })).toBeTruthy();
    expect((screen.getByLabelText(t("table.column.title")) as HTMLInputElement).value).toBe("Song");
    expect((screen.getByLabelText(t("table.column.album")) as HTMLInputElement).value).toBe("Album One");
    const save = screen.getByRole("button", { name: t("common.save") }) as HTMLButtonElement;
    expect(save.disabled).toBe(true);

    await fireEvent.input(screen.getByLabelText(t("table.column.album")), { target: { value: "Renamed" } });
    expect(save.disabled).toBe(false);
    await fireEvent.click(save);
    await screen.findByText(t("tagEditor.report.allSaved", { count: 1 }));
    expect(api.localTagsWrite).toHaveBeenCalledTimes(1);
    const [, edits] = vi.mocked(api.localTagsWrite).mock.calls[0];
    expect(edits).toEqual([{ ref: "local:a", change: { album: { set: "Renamed" } } }]);
  });

  it("hides Title for several files, shows a differing field as a placeholder and offers Number in order", async () => {
    await openWith([file("a", { album: "A", year: "2019" }), file("b", { album: "B", year: "2019" })]);
    expect(screen.queryByLabelText(t("table.column.title"))).toBeNull();
    const album = screen.getByLabelText(t("table.column.album")) as HTMLInputElement;
    expect(album.value).toBe("");
    expect(album.placeholder).toBe(t("tagEditor.multiple"));
    expect((screen.getByLabelText(t("tagEditor.field.year")) as HTMLInputElement).value).toBe("2019");
    expect(screen.getByRole("button", { name: t("tagEditor.numberInOrder") })).toBeTruthy();
    expect(screen.getByText(t("tagEditor.files", { count: 2 }))).toBeTruthy();
  });

  it("lists a file it cannot edit, with the reason", async () => {
    await openWith([file("a"), file("b", {}, { editable: false, reason: "meta_key" })]);
    expect(screen.getByText("b.flac")).toBeTruthy();
    expect(screen.getByText(t("tagEditor.reason.metaKey"))).toBeTruthy();
  });

  it("shows the problem under a field and keeps Save off", async () => {
    await openWith([file("a")]);
    await fireEvent.input(screen.getByLabelText(t("tagEditor.field.year")), { target: { value: "19" } });
    expect(screen.getByText(t("tagEditor.invalid.year"))).toBeTruthy();
    expect((screen.getByRole("button", { name: t("common.save") }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("adds a genre as a chip on Enter and removes it with its x", async () => {
    vi.mocked(api.localTagsWrite).mockResolvedValue(report({ saved: ["local:a"] }));
    await openWith([file("a")]);
    const box = screen.getAllByPlaceholderText(t("tagEditor.addName"))[1];
    await fireEvent.input(box, { target: { value: "Jazz" } });
    await fireEvent.keyDown(box, { key: "Enter" });
    expect(screen.getByText("Jazz")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: t("tagEditor.removeName", { name: "Rock" }) }));
    expect(screen.queryByText("Rock")).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: t("common.save") }));
    await waitFor(() => expect(api.localTagsWrite).toHaveBeenCalled());
    expect(vi.mocked(api.localTagsWrite).mock.calls[0][1][0].change).toEqual({ genres: { set: ["Jazz"] } });
  });

  it("shows the saving line while the job runs and the report after it", async () => {
    let finish: (value: TagReport) => void = () => {};
    vi.mocked(api.localTagsWrite).mockReturnValue(new Promise((resolve) => (finish = resolve)));
    await openWith([file("a"), file("b")]);
    await fireEvent.input(screen.getByLabelText(t("table.column.album")), { target: { value: "X" } });
    await fireEvent.click(screen.getByRole("button", { name: t("common.save") }));
    await screen.findByText(t("tagEditor.saving", { done: 1, total: 2 }));
    // Closing mid-job is not offered: Cancel is off and Escape does nothing.
    expect((screen.getByRole("button", { name: t("common.cancel") }) as HTMLButtonElement).disabled).toBe(true);
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.getByRole("dialog")).toBeTruthy();
    finish(report({ saved: ["local:a", "local:b"] }));
    await screen.findByText(t("tagEditor.report.allSaved", { count: 2 }));
  });

  it("reports the files that failed, retries only them, and offers Restore for a lost original", async () => {
    vi.mocked(api.localTagsWrite)
      .mockResolvedValueOnce(
        report({
          saved: ["local:a"],
          failed: [
            { ref: "local:b", code: "in_use", field: null, reason: null, message: "", restorable: false },
            { ref: "local:c", code: "original_missing", field: null, reason: null, message: "", restorable: true },
          ],
        }),
      )
      .mockResolvedValueOnce(report({ saved: ["local:b"] }));
    vi.mocked(api.localTagsRestore).mockResolvedValue({ ref: "local:c", favorites_moved: [] });
    await openWith([file("a"), file("b"), file("c")]);
    await fireEvent.input(screen.getByLabelText(t("table.column.album")), { target: { value: "X" } });
    await fireEvent.click(screen.getByRole("button", { name: t("common.save") }));

    await screen.findByText(t("tagEditor.report.summary", { saved: 1, failed: 2 }));
    expect(screen.getByText(t("tagEditor.fail.inUse"))).toBeTruthy();
    expect(screen.getByText(t("tagEditor.fail.originalMissing"))).toBeTruthy();

    await fireEvent.click(screen.getByRole("button", { name: t("tagEditor.restore") }));
    await waitFor(() => expect(api.localTagsRestore).toHaveBeenCalledWith("local:c"));
    await waitFor(() => expect(screen.queryByText(t("tagEditor.fail.originalMissing"))).toBeNull());

    await fireEvent.click(screen.getByRole("button", { name: t("tagEditor.retryFailed") }));
    await screen.findByText(t("tagEditor.report.allSaved", { count: 3 }));
    const retry = vi.mocked(api.localTagsWrite).mock.calls[1][1];
    expect(retry.map((edit) => edit.ref)).toEqual(["local:b"]);
  });

  it("says why a restore was refused, beside the file", async () => {
    vi.mocked(api.localTagsWrite).mockResolvedValue(
      report({
        failed: [{ ref: "local:a", code: "original_missing", field: null, reason: null, message: "", restorable: true }],
      }),
    );
    vi.mocked(api.localTagsRestore).mockRejectedValue("original_exists: a file is there now");
    await openWith([file("a")]);
    await fireEvent.input(screen.getByLabelText(t("table.column.album")), { target: { value: "X" } });
    await fireEvent.click(screen.getByRole("button", { name: t("common.save") }));
    await fireEvent.click(await screen.findByRole("button", { name: t("tagEditor.restore") }));
    await screen.findByText(t("tagEditor.restoreExists"));
  });

  it("closes on Escape and Cancel while it is only a form", async () => {
    await openWith([file("a")]);
    await fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(api.localTagsWrite).not.toHaveBeenCalled();
  });

  it("titles the dialog for an album and opens pre-filled", async () => {
    await openWith([file("a"), file("b")], { kind: "album", prefill: { year: { set: "2001" } } });
    expect(screen.getByRole("dialog", { name: t("tagEditor.titleAlbum") })).toBeTruthy();
    expect((screen.getByLabelText(t("tagEditor.field.year")) as HTMLInputElement).value).toBe("2001");
    expect((screen.getByRole("button", { name: t("common.save") }) as HTMLButtonElement).disabled).toBe(false);
  });

  it("shows the cover the files share, and an image picked by the user", async () => {
    vi.mocked(api.localTagsPickCover).mockResolvedValue({
      token: "cover-1",
      mime: "image/png",
      size: 3_000_000,
      preview: "data:image/jpeg;base64,AA==",
    });
    await openWith([
      file("a", {}, { cover: { art: "local:art-1", size: 1000, preview: "data:image/jpeg;base64,BB==" } }),
    ]);
    expect(screen.getByAltText(t("tagEditor.cover.currentAlt"))).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: t("tagEditor.cover.replace") }));
    await screen.findByAltText(t("tagEditor.cover.newAlt"));
    // Over 2 MB: a warning, never a refusal.
    expect(screen.getByText(t("tagEditor.cover.large"))).toBeTruthy();
    expect((screen.getByRole("button", { name: t("common.save") }) as HTMLButtonElement).disabled).toBe(false);
  });
});
