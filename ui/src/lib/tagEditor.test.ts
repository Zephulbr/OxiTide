import { describe, expect, it, vi } from "vitest";
import type { LocalTags, PickedCover, TagEdit, TagFailure, TagProgress, TagReport, TagValues } from "./api";
import {
  createTagEditor,
  numberInOrder,
  parseNumber,
  refusalCode,
  sharedValues,
  valuesOf,
  validDate,
  type TagEditorDeps,
} from "./tagEditor.svelte";

const values = (over: Partial<TagValues> = {}): TagValues => ({
  title: "Song",
  artists: ["Ann"],
  album: "Album One",
  album_artist: "Ann",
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

const file = (id: string, over: Partial<LocalTags> = {}, tags: Partial<TagValues> = {}): LocalTags => ({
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
  job: "job-1",
  saved: [],
  failed: [],
  favorites_moved: [],
  album_moves: [],
  ...over,
});

function rig(files: LocalTags[], write?: (job: string, edits: TagEdit[]) => Promise<TagReport>) {
  let progress: ((event: TagProgress) => void) | null = null;
  const deps: TagEditorDeps = {
    read: vi.fn(async () => files),
    pickCover: vi.fn(async () => null as PickedCover | null),
    write: vi.fn(
      write ?? (async (_job: string, list: TagEdit[]) => report({ saved: list.map((edit) => edit.ref) })),
    ),
    restore: vi.fn(async (ref) => ({ ref, favorites_moved: [] })),
    onProgress: vi.fn(async (handler) => {
      progress = handler;
      return () => {};
    }),
    newJob: () => "job-1",
  };
  const editor = createTagEditor(deps);
  return { editor, deps, emit: (event: TagProgress) => progress?.(event) };
}

const edits = (deps: TagEditorDeps): TagEdit[] => {
  const calls = vi.mocked(deps.write).mock.calls;
  return calls[calls.length - 1]?.[1] ?? [];
};

describe("numberInOrder", () => {
  it("numbers one disc 1 to n with n as the total", () => {
    const numbered = numberInOrder([
      { ref: "local:a", disc: null },
      { ref: "local:b", disc: null },
      { ref: "local:c", disc: null },
    ]);
    expect(numbered.get("local:a")).toEqual({ number: 1, total: 3 });
    expect(numbered.get("local:c")).toEqual({ number: 3, total: 3 });
  });

  it("numbers each disc on its own when the files carry more than one disc number", () => {
    const numbered = numberInOrder([
      { ref: "local:a", disc: 1 },
      { ref: "local:b", disc: 2 },
      { ref: "local:c", disc: 1 },
      { ref: "local:d", disc: 2 },
      { ref: "local:e", disc: 2 },
    ]);
    expect(numbered.get("local:a")).toEqual({ number: 1, total: 2 });
    expect(numbered.get("local:c")).toEqual({ number: 2, total: 2 });
    expect(numbered.get("local:b")).toEqual({ number: 1, total: 3 });
    expect(numbered.get("local:e")).toEqual({ number: 3, total: 3 });
  });

  it("keeps one disc together when every file has the same disc number, and files without one join disc 1", () => {
    const same = numberInOrder([
      { ref: "local:a", disc: 2 },
      { ref: "local:b", disc: 2 },
    ]);
    expect(same.get("local:b")).toEqual({ number: 2, total: 2 });
    const mixed = numberInOrder([
      { ref: "local:a", disc: null },
      { ref: "local:b", disc: 2 },
      { ref: "local:c", disc: 1 },
    ]);
    expect(mixed.get("local:a")).toEqual({ number: 1, total: 2 });
    expect(mixed.get("local:c")).toEqual({ number: 2, total: 2 });
    expect(mixed.get("local:b")).toEqual({ number: 1, total: 1 });
  });
});

describe("the form's rules", () => {
  it("accepts whole numbers from 1 to 65535 and an empty box", () => {
    expect(parseNumber("")).toBeNull();
    expect(parseNumber(" 12 ")).toBe(12);
    expect(parseNumber("65535")).toBe(65535);
    for (const bad of ["0", "65536", "-1", "1.5", "a", "1e3"]) expect(parseNumber(bad)).toBe("invalid");
  });

  it("accepts a 4-digit year or a real ISO date", () => {
    for (const good of ["2019", "1000", "2019-05-01", "2020-02-29"]) expect(validDate(good), good).toBe(true);
    for (const bad of ["19", "0999", "2019-5-1", "2019-13-01", "2019-02-30", "2019-05", "abcd", ""]) {
      expect(validDate(bad), bad).toBe(false);
    }
  });

  it("shows a value the files share and marks one they differ on", () => {
    const shared = sharedValues([
      valuesOf(values({ album: "A", genres: ["Rock", "Pop"] })),
      valuesOf(values({ album: "B", genres: ["Rock", "Pop"] })),
    ]);
    expect(shared.album).toEqual({ mixed: true });
    expect(shared.genres).toEqual({ mixed: false, value: ["Rock", "Pop"] });
    expect(shared.artists).toEqual({ mixed: false, value: ["Ann"] });
  });

  it("reads a refusal's code", () => {
    expect(refusalCode("busy: another tag job is running")).toBe("busy");
    expect(refusalCode(new Error("cover_expired: gone"))).toBe("cover_expired");
    expect(refusalCode("something else")).toBe("");
  });
});

describe("the editor", () => {
  it("opens on one file with its values and saves only what was touched", async () => {
    const { editor, deps } = rig([file("a")]);
    await editor.open(["local:a"]);
    expect(editor.phase).toBe("editing");
    expect(editor.single).toBe(true);
    expect(editor.values.title).toBe("Song");
    expect(editor.values.trackNumber).toBe("1");
    expect(editor.canSave).toBe(false);

    editor.setText("album", "Renamed");
    expect(editor.canSave).toBe(true);
    await editor.save();
    expect(edits(deps)).toEqual([{ ref: "local:a", change: { album: { set: "Renamed" } } }]);
    expect(editor.phase).toBe("report");
    expect(editor.saved).toEqual(["local:a"]);
  });

  it("turns an emptied field into a clear, and trims a text", async () => {
    const { editor, deps } = rig([file("a")]);
    await editor.open(["local:a"]);
    editor.setText("title", "  New  ");
    editor.setText("composer", "");
    editor.setText("trackTotal", "");
    editor.setList("genres", []);
    editor.setCompilation(true);
    await editor.save();
    expect(edits(deps)[0].change).toEqual({
      title: { set: "New" },
      composer: { clear: true },
      trackTotal: { clear: true },
      genres: { clear: true },
      compilation: { set: true },
    });
  });

  it("shows several files by what they share, with a differing field empty and untouched", async () => {
    const { editor, deps } = rig([
      file("a", {}, { album: "Same", year: "2019", track_number: 1 }),
      file("b", {}, { album: "Same", year: "2020", track_number: 2 }),
    ]);
    await editor.open(["local:a", "local:b"]);
    expect(editor.single).toBe(false);
    expect(editor.values.album).toBe("Same");
    expect(editor.shared.year).toEqual({ mixed: true });
    expect(editor.values.year).toBe("");
    expect(editor.touched.year).toBeUndefined();

    editor.setList("genres", ["Jazz"]);
    await editor.save();
    // Every file gets the touched field and nothing else: not the title, not the year.
    expect(edits(deps)).toEqual([
      { ref: "local:a", change: { genres: { set: ["Jazz"] } } },
      { ref: "local:b", change: { genres: { set: ["Jazz"] } } },
    ]);
  });

  it("lists a file the editor cannot write but leaves it out of the job", async () => {
    const { editor, deps } = rig([
      file("a"),
      file("b", { editable: false, reason: "meta_key" }),
      file("c", { editable: false, error: "file_gone", tags: null }),
    ]);
    await editor.open(["local:a", "local:b", "local:c"]);
    expect(editor.files).toHaveLength(3);
    expect(editor.editable.map((entry) => entry.ref)).toEqual(["local:a"]);
    editor.setText("album", "X");
    await editor.save();
    expect(edits(deps).map((edit) => edit.ref)).toEqual(["local:a"]);
  });

  it("cannot save when no file is editable", async () => {
    const { editor } = rig([file("b", { editable: false, reason: "unsupported_format" })]);
    await editor.open(["local:b"]);
    editor.setText("album", "X");
    expect(editor.canSave).toBe(false);
  });

  it("numbers the files in list order, per disc, and a hand-typed number ends it", async () => {
    const { editor, deps } = rig([
      file("a", {}, { disc_number: 1 }),
      file("b", {}, { disc_number: 2 }),
      file("c", {}, { disc_number: 1 }),
    ]);
    await editor.open(["local:a", "local:b", "local:c"]);
    editor.setNumbering(true);
    expect(editor.dirty).toBe(true);
    await editor.save();
    const changes = Object.fromEntries(edits(deps).map((edit) => [edit.ref, edit.change]));
    expect(changes["local:a"]).toMatchObject({ trackNumber: { set: 1 }, trackTotal: { set: 2 } });
    expect(changes["local:c"]).toMatchObject({ trackNumber: { set: 2 }, trackTotal: { set: 2 } });
    expect(changes["local:b"]).toMatchObject({ trackNumber: { set: 1 }, trackTotal: { set: 1 } });

    const other = rig([file("a"), file("b")]);
    await other.editor.open(["local:a", "local:b"]);
    other.editor.setNumbering(true);
    other.editor.setText("trackNumber", "5");
    expect(other.editor.numbering).toBe(false);
    await other.editor.save();
    expect(edits(other.deps).map((edit) => edit.change.trackNumber)).toEqual([{ set: 5 }, { set: 5 }]);
  });

  it("refuses to save a form with a problem and says which field", async () => {
    const { editor } = rig([file("a", {}, { track_number: null, track_total: null, year: null })]);
    await editor.open(["local:a"]);
    editor.setText("trackNumber", "0");
    expect(editor.errors.trackNumber).toBe("tagEditor.invalid.number");
    editor.setText("trackNumber", "7");
    editor.setText("trackTotal", "5");
    expect(editor.errors.trackNumber).toBe("tagEditor.invalid.aboveTotal");
    editor.setText("trackNumber", "");
    expect(editor.errors.trackTotal).toBe("tagEditor.invalid.totalNeedsNumber");
    editor.setText("trackNumber", "2");
    expect(editor.errors).toEqual({});
    editor.setText("year", "19");
    expect(editor.errors.year).toBe("tagEditor.invalid.year");
    expect(editor.canSave).toBe(false);
    editor.setText("year", "2019-05-01");
    editor.setList("artists", ["A; B"]);
    expect(editor.errors.artists).toBe("tagEditor.invalid.separator");
    editor.setList("artists", ["A", "B"]);
    expect(editor.canSave).toBe(true);
  });

  it("reports progress while the job runs, then the report", async () => {
    let finish: (report: TagReport) => void = () => {};
    const { editor, emit } = rig([file("a"), file("b")], () => new Promise((resolve) => (finish = resolve)));
    await editor.open(["local:a", "local:b"]);
    editor.setText("album", "X");
    const saving = editor.save();
    await vi.waitFor(() => expect(editor.phase).toBe("saving"));
    expect(editor.progress).toEqual({ done: 0, total: 2, waiting: false });
    emit({ job: "other-job", done: 2, total: 2, waiting: false });
    emit({ job: "job-1", done: 0, total: 2, waiting: true });
    expect(editor.progress).toEqual({ done: 0, total: 2, waiting: true });
    emit({ job: "job-1", done: 1, total: 2, waiting: false });
    expect(editor.progress).toEqual({ done: 1, total: 2, waiting: false });
    editor.close();
    expect(editor.phase, "closing mid-job is not offered").toBe("saving");
    finish(report({ saved: ["local:a", "local:b"] }));
    await saving;
    expect(editor.phase).toBe("report");
    expect(editor.progress).toBeNull();
  });

  it("retries only the files that failed, with the same change, and merges the report", async () => {
    const calls: string[][] = [];
    const write = vi.fn(async (_job: string, list: TagEdit[]) => {
      calls.push(list.map((edit) => edit.ref));
      if (calls.length === 1) {
        return report({
          saved: ["local:a"],
          failed: [
            { ref: "local:b", code: "in_use", field: null, reason: null, message: "", restorable: false },
          ],
        });
      }
      return report({ saved: list.map((edit) => edit.ref) });
    });
    const { editor } = rig([file("a"), file("b")], write);
    await editor.open(["local:a", "local:b"]);
    editor.setText("album", "X");
    await editor.save();
    expect(editor.failed.map((failure) => failure.ref)).toEqual(["local:b"]);
    await editor.retry();
    expect(calls).toEqual([["local:a", "local:b"], ["local:b"]]);
    expect(editor.failed).toEqual([]);
    expect(editor.saved.sort()).toEqual(["local:a", "local:b"]);
    expect(write.mock.calls[1][1][0].change).toEqual({ album: { set: "X" } });
  });

  it("restores a kept copy and moves the file from the failures to the saved ones", async () => {
    const lost: TagFailure = {
      ref: "local:a",
      code: "original_missing",
      field: null,
      reason: null,
      message: "",
      restorable: true,
    };
    const { editor, deps } = rig([file("a")], async () => report({ failed: [lost] }));
    const saved = vi.fn();
    editor.onSaved(saved);
    await editor.open(["local:a"]);
    editor.setText("album", "X");
    await editor.save();
    expect(editor.failed).toHaveLength(1);
    await editor.restore("local:a");
    expect(deps.restore).toHaveBeenCalledWith("local:a");
    expect(editor.failed).toEqual([]);
    expect(editor.saved).toEqual(["local:a"]);
    expect(saved).toHaveBeenCalledTimes(1);
  });

  it("keeps the restore refusal beside its file", async () => {
    const lost: TagFailure = {
      ref: "local:a",
      code: "original_missing",
      field: null,
      reason: null,
      message: "",
      restorable: true,
    };
    const { editor, deps } = rig([file("a")], async () => report({ failed: [lost] }));
    vi.mocked(deps.restore).mockRejectedValueOnce("original_exists: a file is there now");
    await editor.open(["local:a"]);
    editor.setText("album", "X");
    await editor.save();
    await editor.restore("local:a");
    expect(editor.restoreErrors["local:a"]).toBe("original_exists");
    expect(editor.failed).toHaveLength(1);
  });

  it("returns to the form with the refusal's code when the job is refused", async () => {
    const { editor } = rig([file("a")], async () => {
      throw "busy: another tag job is running";
    });
    await editor.open(["local:a"]);
    editor.setText("album", "X");
    await editor.save();
    expect(editor.phase).toBe("editing");
    expect(editor.jobError).toBe("busy");
    expect(editor.canSave).toBe(true);
  });

  it("tells the views which files were saved, once per job", async () => {
    const { editor } = rig([file("a")], async () =>
      report({ saved: ["local:a"], album_moves: [{ from: "local:album-1", to: "local:album-2" }] }),
    );
    const listener = vi.fn();
    const off = editor.onSaved(listener);
    await editor.open(["local:a"]);
    editor.setText("album", "X");
    await editor.save();
    expect(listener).toHaveBeenCalledTimes(1);
    expect(listener.mock.calls[0][0].album_moves).toEqual([{ from: "local:album-1", to: "local:album-2" }]);
    off();
  });

  it("lets a job run without the modal tell the views (tag health's one-click fix)", () => {
    const { editor } = rig([file("a")]);
    const listener = vi.fn();
    const off = editor.onSaved(listener);
    const done = report({ saved: ["local:a"] });
    editor.notifySaved(done);
    expect(listener).toHaveBeenCalledWith(done);
    off();
    editor.notifySaved(done);
    expect(listener).toHaveBeenCalledTimes(1);
  });

  it("opens only for local refs: a TIDAL ref never reaches the backend", async () => {
    const { editor, deps } = rig([file("a")]);
    await editor.open(["tidal:1"]);
    expect(editor.phase).toBe("closed");
    expect(deps.read).not.toHaveBeenCalled();
    await editor.open(["tidal:1", "local:a"]);
    expect(deps.read).toHaveBeenCalledWith(["local:a"]);
  });

  it("starts with a prefilled change, its fields marked touched (T40's Fix…)", async () => {
    const { editor, deps } = rig([file("a"), file("b")]);
    await editor.open(["local:a", "local:b"], {
      prefill: { albumArtist: { set: "Various Artists" }, compilation: { set: true }, frontCover: { set: { source: "folder" } } },
    });
    expect(editor.values.albumArtist).toBe("Various Artists");
    expect(editor.touched.albumArtist).toBe(true);
    expect(editor.cover).toEqual({ kind: "folder" });
    expect(editor.canSave).toBe(true);
    await editor.save();
    expect(edits(deps)[0].change).toEqual({
      albumArtist: { set: "Various Artists" },
      compilation: { set: true },
      frontCover: { set: { source: "folder" } },
    });
  });

  it("sends the picked cover by token, and clears or undoes it", async () => {
    const { editor, deps } = rig([file("a")]);
    vi.mocked(deps.pickCover).mockResolvedValueOnce({ token: "cover-1", mime: "image/png", size: 10, preview: null });
    await editor.open(["local:a"]);
    await editor.pickCover();
    expect(editor.cover.kind).toBe("picked");
    await editor.save();
    expect(edits(deps)[0].change).toEqual({ frontCover: { set: { source: "file", token: "cover-1" } } });

    const other = rig([file("a")]);
    await other.editor.open(["local:a"]);
    other.editor.removeCover();
    expect(other.editor.dirty).toBe(true);
    other.editor.keepCover();
    expect(other.editor.dirty).toBe(false);
    other.editor.removeCover();
    await other.editor.save();
    expect(edits(other.deps)[0].change).toEqual({ frontCover: { clear: true } });
  });

  it("forgets a cover whose token expired and shows the form again", async () => {
    const { editor, deps } = rig([file("a")], async () => {
      throw "cover_expired: the picked image is no longer kept";
    });
    vi.mocked(deps.pickCover).mockResolvedValueOnce({ token: "gone", mime: "image/png", size: 10, preview: null });
    await editor.open(["local:a"]);
    await editor.pickCover();
    await editor.save();
    expect(editor.jobError).toBe("cover_expired");
    expect(editor.cover).toEqual({ kind: "untouched" });
  });

  it("puts a field back to what the files have", async () => {
    const { editor } = rig([file("a")]);
    await editor.open(["local:a"]);
    editor.setText("album", "Changed");
    expect(editor.dirty).toBe(true);
    editor.undo("album");
    expect(editor.values.album).toBe("Album One");
    expect(editor.dirty).toBe(false);
  });

  it("shows a read failure instead of a form", async () => {
    const deps: TagEditorDeps = {
      read: vi.fn(async () => {
        throw new Error("the local library is still opening");
      }),
      pickCover: vi.fn(),
      write: vi.fn(),
      restore: vi.fn(),
      onProgress: vi.fn(),
      newJob: () => "j",
    };
    const editor = createTagEditor(deps);
    await editor.open(["local:a"]);
    // The library's own wording is translated where it is known.
    expect(editor.readError).toBe("The library is still opening. Try again in a moment.");
    expect(editor.canSave).toBe(false);
    editor.close();
    expect(editor.phase).toBe("closed");
  });
});
