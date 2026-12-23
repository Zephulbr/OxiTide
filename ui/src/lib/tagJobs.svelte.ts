import { listen } from "@tauri-apps/api/event";
import { SvelteMap } from "svelte/reactivity";
import { api, LOCAL_TAGS_PROGRESS_EVENT, type IndexedTags, type TagEdit, type TagProgress, type TagReport } from "./api";
import { errorMessage } from "./errors";
import type { TrackRef } from "./refs";
import { refusalCode, tagEditor } from "./tagEditor.svelte";

/// Tag health's writes (V2-D40), in the background: the page stays usable while files are
/// written, and one more change waits its turn. The backend runs one tag job at a time
/// (`local_tags_write`), so everything the page writes goes through one line, in order.
///
/// No two jobs of the line write the same file: a row whose files are still being written
/// cannot be applied (`touches`), because its change was worked out from what they said before.

/// What a row's job is doing, for the closed row.
export type RowJob =
  /// Behind another job.
  | { state: "waiting" }
  /// `scanning`: it waits for a library scan to end first.
  | { state: "saving"; done: number; total: number; scanning: boolean }
  /// Every file is written; the check has not run again yet.
  | { state: "saved"; count: number; at: number }
  /// Nothing was written; `code` says why.
  | { state: "refused"; code: string };

export type Progress = Omit<TagProgress, "job">;
export type Names = ReadonlyMap<TrackRef, IndexedTags>;

export interface TagJobsDeps {
  write(job: string, edits: TagEdit[]): Promise<TagReport>;
  /// Listens for the jobs' progress; resolves to the unlisten function.
  onProgress(handler: (progress: TagProgress) => void): Promise<() => void>;
  newJob(): string;
  /// Tells the Local views the files were saved (what the editor's modal does after its jobs).
  notifySaved(report: TagReport): void;
  now(): number;
}

const defaultDeps: TagJobsDeps = {
  write: (job, edits) => api.localTagsWrite(job, edits),
  onProgress: (handler) => listen<TagProgress>(LOCAL_TAGS_PROGRESS_EVENT, (event) => handler(event.payload)),
  newJob: () => `fix-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`,
  notifySaved: (report) => tagEditor.notifySaved(report),
  now: () => Date.now(),
};

export function createTagJobs(deps: TagJobsDeps = defaultDeps) {
  const rows = new SvelteMap<string, RowJob>();
  /// The files of the rows' jobs that have not finished.
  const files = new SvelteMap<string, ReadonlySet<TrackRef>>();
  let line: Promise<unknown> = Promise.resolve();

  async function sendNow(edits: TagEdit[], onProgress: (progress: Progress) => void): Promise<TagReport> {
    const job = deps.newJob();
    onProgress({ done: 0, total: edits.length, waiting: false });
    let unlisten: (() => void) | null = null;
    try {
      unlisten = await deps.onProgress((event) => {
        if (event.job === job) onProgress({ done: event.done, total: event.total, waiting: event.waiting });
      });
    } catch {
      // The job runs without its progress.
    }
    try {
      const report = await deps.write(job, edits);
      if (report.saved.length > 0) deps.notifySaved(report);
      return report;
    } finally {
      unlisten?.();
    }
  }

  /// Writes the edits after everything sent before them. Rejects when the job is refused.
  function send(edits: TagEdit[], onProgress: (progress: Progress) => void): Promise<TagReport> {
    const turn = line.then(() => sendNow(edits, onProgress));
    line = turn.catch(() => {});
    return turn;
  }

  /// Writes a row's edits. Answers the report when a file failed, for the dialog to show; the
  /// row itself says the rest.
  async function write(key: string, edits: TagEdit[]): Promise<TagReport | null> {
    if (edits.length === 0 || files.has(key)) return null;
    rows.set(key, { state: "waiting" });
    files.set(key, new Set(edits.map((edit) => edit.ref)));
    try {
      const report = await send(edits, ({ done, total, waiting }) => {
        rows.set(key, { state: "saving", done, total, scanning: waiting });
      });
      if (report.failed.length > 0) {
        rows.delete(key);
        return report;
      }
      rows.set(key, { state: "saved", count: report.saved.length, at: deps.now() });
    } catch (error) {
      rows.set(key, { state: "refused", code: refusalCode(error) || errorMessage(error) });
    } finally {
      files.delete(key);
    }
    return null;
  }

  return {
    send,
    write,
    /// What the row's last job is doing, or `null`.
    row: (key: string): RowJob | null => rows.get(key) ?? null,
    /// Whether a row's job is still to finish.
    get busy() {
      return files.size > 0;
    },
    /// The files written since the check last ran, over every row.
    get saved() {
      let saved = 0;
      for (const row of rows.values()) if (row.state === "saved") saved += row.count;
      return saved;
    },
    /// Whether a job that has not finished writes one of these files.
    touches(refs: Iterable<TrackRef>): boolean {
      if (files.size === 0) return false;
      const all = [...files.values()];
      for (const ref of refs) if (all.some((set) => set.has(ref))) return true;
      return false;
    },
    /// The check ran at `at`: what was saved before is in its answer.
    settle(at: number) {
      for (const [key, row] of [...rows]) if (row.state === "saved" && row.at <= at) rows.delete(key);
    },
    /// Forgets why a row's job was refused (the row was opened again).
    clear(key: string) {
      if (rows.get(key)?.state === "refused") rows.delete(key);
    },
  };
}

export type TagJobs = ReturnType<typeof createTagJobs>;

/// The app's one line of tag health jobs: they go on when the page is left.
export const tagJobs = createTagJobs();
