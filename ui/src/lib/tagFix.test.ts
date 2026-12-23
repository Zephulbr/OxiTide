import { describe, expect, it, vi } from "vitest";
import type { TagEdit, TagFailure, TagProgress, TagReport } from "./api";
import type { TrackRef } from "./refs";
import { createTagFix, type TagFixDeps } from "./tagFix.svelte";
import { createTagJobs, type TagJobsDeps } from "./tagJobs.svelte";
import { FIXES, edit, fix, indexed, issue } from "./tagHealthFixtures";

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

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
  const deps: TagFixDeps & TagJobsDeps = {
    read: vi.fn(async (refs: TrackRef[]) => refs.map((ref) => indexed(ref))),
    write: vi.fn(write ?? (async (_job: string, list: TagEdit[]) => report({ saved: list.map((entry) => entry.ref) }))),
    restore: vi.fn(async (ref) => ({ ref, favorites_moved: [] })),
    onProgress: vi.fn(async (handler) => {
      progress = handler;
      return () => {};
    }),
    newJob: () => "job-1",
    notifySaved: vi.fn(),
    now: () => 0,
  };
  return { fix: createTagFix(deps, createTagJobs(deps)), deps, emit: (event: TagProgress) => progress?.(event) };
}

describe("the files an open row's job could not save", () => {
  const names = (...ids: string[]) => new Map(ids.map((id) => [`local:${id}` as TrackRef, indexed(`local:${id}`)]));

  it("open the dialog on the report, take in another job's, and can be tried again", async () => {
    const { fix: dialog, deps } = rig();
    const [a, b] = FIXES.year().edits;
    dialog.showFailed(report({ saved: ["local:a"], failed: [failure("local:b")] }), [a, b], names("a", "b"));
    expect(dialog.phase).toBe("report");
    expect([dialog.saved, dialog.failed.map((entry) => entry.ref)]).toEqual([["local:a"], ["local:b"]]);
    const other = edit("c", { title: { set: "C" } });
    dialog.showFailed(report({ failed: [failure("local:c")] }), [other], names("c"));
    expect(dialog.failed.map((entry) => entry.ref)).toEqual(["local:b", "local:c"]);
    expect(dialog.now.get("local:c")?.title).toBe("Title of c");
    await dialog.retry();
    expect(vi.mocked(deps.write).mock.calls[0][1]).toEqual([b, other]);
    expect(dialog.failed).toEqual([]);
    dialog.close();
    expect(dialog.phase).toBe("closed");
  });
});

describe("the review dialog's job", () => {
  it("still opens, and still writes, when what the files say now cannot be read", async () => {
    const { fix: dialog, deps } = rig();
    vi.mocked(deps.read).mockRejectedValue(new Error("the library is closed"));
    dialog.openAll([issue("inconsistent_year", "A", { fix: FIXES.year() })]);
    await settle();
    expect(dialog.nowLoaded).toBe(true);
    expect(dialog.now.size).toBe(0);
    await dialog.apply();
    expect(deps.write).toHaveBeenCalledTimes(1);
  });

  it("drops an answer that belongs to a dialog closed since", async () => {
    const { fix: dialog } = rig();
    dialog.openAll([issue("inconsistent_year", "A", { fix: FIXES.year() })]);
    dialog.close();
    await settle();
    expect(dialog.now.size).toBe(0);
  });

  it("writes nothing until confirmed, then passes the fix's own edits, unchanged", async () => {
    const { fix: dialog, deps } = rig();
    const entry = issue("inconsistent_year", "A", { fix: FIXES.year() });
    dialog.openAll([entry]);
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
    dialog.openAll([issue("inconsistent_year", "A", { fix: FIXES.year() })]);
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
    dialog.openAll([issue("inconsistent_year", "A", { fix: FIXES.year() })]);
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
    dialog.openAll([entry]);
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
    dialog.openAll([issue("inconsistent_year", "A", { fix: FIXES.year() })]);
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
    dialog.openAll([issue("inconsistent_year", "A", { fix: FIXES.year() })]);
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
    dialog.openAll([issue("inconsistent_year", "A", { fix: FIXES.year() })]);
    await dialog.apply();
    await dialog.restore("local:a");
    expect(dialog.restoreErrors["local:a"]).toBe("original_exists");
    expect(dialog.failed).toHaveLength(1);
  });
});

describe("several fixes at once", () => {
  const year = () => issue("inconsistent_year", "Year", { fix: FIXES.year() });
  const spelling = () =>
    issue("near_duplicate_artist", "Artist", {
      fix: fix("most_common_spelling", [
        edit("b", { artists: { set: ["The Beatles"] } }),
        edit("c", { artists: { set: ["The Beatles"] } }),
      ]),
    });

  it("writes each file once, its changes joined, and only the ticked fixes", async () => {
    const { fix: dialog, deps } = rig();
    const list = [spelling(), issue("missing_year", "No fix"), year()];
    dialog.openAll(list);
    expect(dialog.issues).toHaveLength(2);
    expect(dialog.tickedCount).toBe(2);
    expect(dialog.edits).toEqual([
      edit("b", { artists: { set: ["The Beatles"] }, year: { set: "1969" } }),
      edit("c", { artists: { set: ["The Beatles"] } }),
      edit("a", { year: { set: "1969" } }),
    ]);

    dialog.toggle(list[2]);
    expect(dialog.isTicked(list[2])).toBe(false);
    expect(dialog.edits).toBe(list[0].fix?.edits);
    dialog.toggle(list[0]);
    expect(dialog.edits).toEqual([]);
    await dialog.apply();
    expect(deps.write).not.toHaveBeenCalled();
    dialog.toggle(list[2]);
    await dialog.apply();
    expect(vi.mocked(deps.write).mock.calls[0][1]).toBe(list[2].fix?.edits);
  });

  it("does not open with nothing to fix, and forgets the ticks when it closes", () => {
    const { fix: dialog } = rig();
    dialog.openAll([issue("missing_year", "No fix")]);
    expect(dialog.phase).toBe("closed");
    const entry = year();
    dialog.openAll([entry, spelling()]);
    dialog.toggle(entry);
    dialog.close();
    dialog.openAll([entry, spelling()]);
    expect(dialog.isTicked(entry)).toBe(true);
  });
});
