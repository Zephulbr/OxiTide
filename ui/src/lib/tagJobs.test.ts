import { describe, expect, it, vi } from "vitest";
import type { TagEdit, TagFailure, TagProgress, TagReport } from "./api";
import type { TrackRef } from "./refs";
import { edit } from "./tagHealthFixtures";
import { createTagJobs, type TagJobsDeps } from "./tagJobs.svelte";

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

const report = (over: Partial<TagReport> = {}): TagReport => ({
  job: "j",
  saved: [],
  failed: [],
  favorites_moved: [],
  album_moves: [],
  ...over,
});

const failure = (ref: TrackRef): TagFailure => ({ ref, code: "in_use", field: null, reason: null, message: "english only", restorable: false });
const year = (...ids: string[]): TagEdit[] => ids.map((id) => edit(id, { year: { set: "1994" } }));

/// Jobs whose writes end when the test says so, in the order they were started.
function rig() {
  const running: { job: string; edits: TagEdit[]; end: (report?: TagReport) => void; refuse: (error: Error) => void }[] = [];
  let progress: ((event: TagProgress) => void) | null = null;
  let jobs = 0;
  let clock = 100;
  const deps: TagJobsDeps = {
    write: vi.fn(
      (job: string, edits: TagEdit[]) =>
        new Promise<TagReport>((resolve, reject) => {
          running.push({ job, edits, end: (done) => resolve(done ?? report({ saved: edits.map((entry) => entry.ref) })), refuse: reject });
        }),
    ),
    onProgress: vi.fn(async (handler) => {
      progress = handler;
      return () => {};
    }),
    newJob: () => `job-${(jobs += 1)}`,
    notifySaved: vi.fn(),
    now: () => clock,
  };
  return { line: createTagJobs(deps), deps, running, emit: (event: TagProgress) => progress?.(event), at: (time: number) => (clock = time) };
}

describe("the line of tag jobs", () => {
  it("writes one row after another, in order, and says where each is", async () => {
    const { line, running, emit, deps } = rig();
    const first = line.write("one", year("a", "b"));
    const second = line.write("two", year("c"));
    await settle();
    expect(running).toHaveLength(1);
    expect(line.row("one")).toEqual({ state: "saving", done: 0, total: 2, scanning: false });
    expect(line.row("two")).toEqual({ state: "waiting" });
    expect(line.row("three")).toBeNull();
    emit({ job: "other", done: 9, total: 9, waiting: false });
    emit({ job: "job-1", done: 1, total: 2, waiting: true });
    expect(line.row("one")).toEqual({ state: "saving", done: 1, total: 2, scanning: true });
    expect(line.busy).toBe(true);

    running[0].end();
    expect(await first).toBeNull();
    await settle();
    expect(line.row("one")).toEqual({ state: "saved", count: 2, at: 100 });
    expect(running[1].edits.map((entry) => entry.ref)).toEqual(["local:c"]);
    running[1].end();
    await second;
    expect([line.busy, line.saved]).toEqual([false, 3]);
    expect(deps.notifySaved).toHaveBeenCalledTimes(2);
  });

  it("knows the files a job has yet to finish, so no second job is made from what they said before", async () => {
    const { line, running } = rig();
    const list = year("a", "b");
    const job = line.write("one", list);
    await settle();
    expect(line.touches(["local:z", "local:b"])).toBe(true);
    expect(line.touches(["local:z"])).toBe(false);
    // The same row again is not a second job.
    expect(await line.write("one", list)).toBeNull();
    expect(await line.write("none", [])).toBeNull();
    running[0].end();
    await job;
    expect(line.touches(["local:b"])).toBe(false);
    expect(running).toHaveLength(1);
  });

  it("forgets what was saved once a check that ran later has answered", async () => {
    const { line, running, at } = rig();
    const job = line.write("one", year("a"));
    await settle();
    at(200);
    running[0].end();
    await job;
    line.settle(150);
    expect(line.row("one")?.state).toBe("saved");
    line.settle(250);
    expect(line.row("one")).toBeNull();
  });

  it("hands back the report when a file failed, and goes on with the next job", async () => {
    const { line, running, deps } = rig();
    const first = line.write("one", year("a", "b"));
    const second = line.write("two", year("c"));
    await settle();
    const failed = report({ failed: [failure("local:a"), failure("local:b")] });
    running[0].end(failed);
    expect(await first).toBe(failed);
    // The row is as before: its problem is still there.
    expect(line.row("one")).toBeNull();
    expect(deps.notifySaved).not.toHaveBeenCalled();
    await settle();
    running[1].end();
    await second;
    expect(line.row("two")?.state).toBe("saved");
  });

  it("keeps why a job was refused until the row is opened again", async () => {
    const { line, running } = rig();
    const job = line.write("one", year("a"));
    await settle();
    running[0].refuse(new Error("busy: another tag job is running"));
    expect(await job).toBeNull();
    expect(line.row("one")).toEqual({ state: "refused", code: "busy" });
    line.settle(1_000);
    expect(line.row("one")?.state).toBe("refused");
    line.clear("one");
    expect(line.row("one")).toBeNull();
    // The line is free again.
    void line.write("one", year("a"));
    await settle();
    expect(running).toHaveLength(2);
  });
});
