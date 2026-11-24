import { describe, expect, it, vi } from "vitest";
import type { LocalTags, TagEdit, TagFailure, TagProgress, TagReport } from "./api";
import type { TrackRef } from "./refs";
import { FILES_FIRST, FILES_MORE, createTagFix, type TagFixDeps } from "./tagFix.svelte";
import { FIXES, edit, fix, issue } from "./tagHealthFixtures";

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

const file = (ref: TrackRef, title: string | null): LocalTags => ({
  ref,
  file_name: `${ref.slice(6)}.flac`,
  format: "flac",
  editable: true,
  reason: null,
  error: null,
  tags: title === null ? null : ({ title } as LocalTags["tags"]),
  cover: null,
});

const report = (over: Partial<TagReport> = {}): TagReport => ({
  job: "j",
  saved: [],
  failed: [],
  favorites_moved: [],
  album_moves: [],
  ...over,
});

const failure = (ref: TrackRef, over: Partial<TagFailure> = {}): TagFailure => ({
  ref,
  code: "in_use",
  field: null,
  reason: null,
  message: "english only",
  restorable: false,
  ...over,
});

function rig(write?: (job: string, edits: TagEdit[]) => Promise<TagReport>) {
  let progress: ((event: TagProgress) => void) | null = null;
  const deps: TagFixDeps = {
    read: vi.fn(async (refs: TrackRef[]) => refs.map((ref) => file(ref, `Title of ${ref.slice(6)}`))),
    write: vi.fn(write ?? (async (_job: string, list: TagEdit[]) => report({ saved: list.map((entry) => entry.ref) }))),
    restore: vi.fn(async (ref) => ({ ref, favorites_moved: [] })),
    onProgress: vi.fn(async (handler) => {
      progress = handler;
      return () => {};
    }),
    newJob: () => "job-1",
    notifySaved: vi.fn(),
  };
  return { fix: createTagFix(deps), deps, emit: (event: TagProgress) => progress?.(event) };
}

describe("the one-click fix", () => {
  it("opens only for an issue that has a fix, and reads the first files' titles", async () => {
    const { fix: dialog, deps } = rig();
    dialog.open(issue("missing_title", "A"));
    expect(dialog.phase).toBe("closed");
    dialog.open(issue("inconsistent_year", "A", { fix: fix("most_common_value", []) }));
    expect(dialog.phase).toBe("closed");

    const entry = issue("inconsistent_year", "A", { fix: FIXES.year() });
    dialog.open(entry);
    expect(dialog.phase).toBe("confirm");
    expect(dialog.edits).toBe(entry.fix?.edits);
    await settle();
    expect(deps.read).toHaveBeenCalledWith(["local:a", "local:b"]);
    expect(dialog.names["local:a"]).toBe("Title of a");
  });

  it("names a file by its title, else its file name, and lists more files a page at a time", async () => {
    const many = Array.from({ length: 80 }, (_, index) => edit(`f${index}`, { year: { set: "1969" } }));
    const { fix: dialog, deps } = rig();
    vi.mocked(deps.read).mockImplementation(async (refs) =>
      refs.map((ref) => file(ref, ref === "local:f0" ? null : `T ${ref}`)),
    );
    dialog.open(issue("inconsistent_year", "A", { fix: fix("most_common_value", many) }));
    await settle();
    expect(dialog.shown).toBe(FILES_FIRST);
    expect(vi.mocked(deps.read).mock.calls[0][0]).toHaveLength(FILES_FIRST);
    expect(dialog.names["local:f0"]).toBe("f0.flac");
    dialog.showMore();
    await settle();
    expect(dialog.shown).toBe(FILES_FIRST + FILES_MORE);
    // Only the files not read yet are asked for.
    expect(vi.mocked(deps.read).mock.calls[1][0]).toHaveLength(FILES_MORE);
  });

  it("writes nothing until confirmed, then passes the fix's own edits, unchanged", async () => {
    const { fix: dialog, deps } = rig();
    const entry = issue("inconsistent_year", "A", { fix: FIXES.year() });
    dialog.open(entry);
    await settle();
    expect(deps.write).not.toHaveBeenCalled();
    await dialog.apply();
    expect(deps.write).toHaveBeenCalledTimes(1);
    const [job, sent] = vi.mocked(deps.write).mock.calls[0];
    expect(job).toBe("job-1");
    // The very array of the fix, not a copy: nothing was mapped, filtered or rebuilt.
    expect(sent).toBe(entry.fix?.edits);
    expect(dialog.phase).toBe("report");
    expect(dialog.saved).toEqual(["local:a", "local:b"]);
    expect(deps.notifySaved).toHaveBeenCalledTimes(1);
  });

  it("follows the job's progress and clears it at the end", async () => {
    let finish: (value: TagReport) => void = () => {};
    const { fix: dialog, emit } = rig(() => new Promise<TagReport>((resolve) => (finish = resolve)));
    dialog.open(issue("inconsistent_year", "A", { fix: FIXES.year() }));
    const running = dialog.apply();
    await settle();
    expect(dialog.phase).toBe("saving");
    emit({ job: "other", done: 9, total: 9, waiting: false });
    emit({ job: "job-1", done: 1, total: 2, waiting: false });
    expect(dialog.progress).toEqual({ done: 1, total: 2, waiting: false });
    // Closing is refused while the job runs.
    dialog.close();
    expect(dialog.phase).toBe("saving");
    finish(report({ saved: ["local:a", "local:b"] }));
    await running;
    expect(dialog.progress).toBeNull();
    dialog.close();
    expect(dialog.phase).toBe("closed");
  });

  it("does not tell the views anything when nothing was saved, and lists what failed", async () => {
    const { fix: dialog, deps } = rig(async () =>
      report({ failed: [failure("local:a"), failure("local:b", { code: "read_only" })] }),
    );
    dialog.open(issue("inconsistent_year", "A", { fix: FIXES.year() }));
    await dialog.apply();
    expect(dialog.phase).toBe("report");
    expect(dialog.failed.map((entry) => entry.code)).toEqual(["in_use", "read_only"]);
    expect(deps.notifySaved).not.toHaveBeenCalled();
  });

  it("retries only the failed files, with the same edit objects", async () => {
    let calls = 0;
    const { fix: dialog, deps } = rig(async (_job, list) => {
      calls += 1;
      return calls === 1
        ? report({ saved: ["local:a"], failed: [failure("local:b")] })
        : report({ saved: list.map((entry) => entry.ref) });
    });
    const entry = issue("inconsistent_year", "A", { fix: FIXES.year() });
    dialog.open(entry);
    await dialog.apply();
    await dialog.retry();
    const second = vi.mocked(deps.write).mock.calls[1][1];
    expect(second).toHaveLength(1);
    expect(second[0]).toBe(entry.fix?.edits[1]);
    expect(dialog.saved.sort()).toEqual(["local:a", "local:b"]);
    expect(dialog.failed).toEqual([]);
  });

  it("answers a refused job (busy) on the confirmation, which stays open to try again", async () => {
    let calls = 0;
    const { fix: dialog } = rig(async (_job, list) => {
      calls += 1;
      if (calls === 1) throw new Error("busy: another tag job is running");
      return report({ saved: list.map((entry) => entry.ref) });
    });
    dialog.open(issue("inconsistent_year", "A", { fix: FIXES.year() }));
    await dialog.apply();
    expect(dialog.phase).toBe("confirm");
    expect(dialog.jobError).toBe("busy");
    await dialog.apply();
    expect(dialog.phase).toBe("report");
    expect(dialog.jobError).toBe("");
  });

  it("restores a file whose original went missing, and tells the views", async () => {
    const { fix: dialog, deps } = rig(async () =>
      report({ failed: [failure("local:a", { code: "original_missing", restorable: true })] }),
    );
    dialog.open(issue("inconsistent_year", "A", { fix: FIXES.year() }));
    await dialog.apply();
    await dialog.restore("local:a");
    expect(deps.restore).toHaveBeenCalledWith("local:a");
    expect(dialog.failed).toEqual([]);
    expect(dialog.saved).toContain("local:a");
    expect(deps.notifySaved).toHaveBeenCalledTimes(1);
  });

  it("keeps a failed restore's code, for the view to word", async () => {
    const { fix: dialog, deps } = rig(async () =>
      report({ failed: [failure("local:a", { code: "original_missing", restorable: true })] }),
    );
    vi.mocked(deps.restore).mockRejectedValue(new Error("original_exists: a file with that name is there"));
    dialog.open(issue("inconsistent_year", "A", { fix: FIXES.year() }));
    await dialog.apply();
    await dialog.restore("local:a");
    expect(dialog.restoreErrors["local:a"]).toBe("original_exists");
    expect(dialog.failed).toHaveLength(1);
  });
});
