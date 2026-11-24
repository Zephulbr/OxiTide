import { listen } from "@tauri-apps/api/event";
import {
  api,
  LOCAL_TAGS_PROGRESS_EVENT,
  type LocalTags,
  type TagEdit,
  type TagFailure,
  type TagHealthIssue,
  type TagProgress,
  type TagReport,
  type TagRestored,
} from "./api";
import { errorMessage } from "./errors";
import { createFileNames } from "./fileNames.svelte";
import type { TrackRef } from "./refs";
import { refusalCode, tagEditor } from "./tagEditor.svelte";

/// The one-click fix of a tag health issue (V2-D40): the dialog's state. It shows the exact
/// change first and writes nothing until the user confirms; then it runs the fix's own `edits`,
/// unchanged, through T38's job (`local_tags_write`), and shows the job's report with the
/// editor's words (`tagFailure.ts`). `TagFixDialog.svelte` is the one view of it.

/// Files the confirmation lists at first, and how many more each *Show more* adds.
export const FILES_FIRST = 20;
export const FILES_MORE = 50;

export type FixPhase = "closed" | "confirm" | "saving" | "report";

export interface TagFixDeps {
  /// The files' titles and names, for listing them.
  read(refs: TrackRef[]): Promise<LocalTags[]>;
  write(job: string, edits: TagEdit[]): Promise<TagReport>;
  restore(ref: TrackRef): Promise<TagRestored>;
  /// Listens for the job's progress; resolves to the unlisten function.
  onProgress(handler: (progress: TagProgress) => void): Promise<() => void>;
  newJob(): string;
  /// Tells the Local views the files were saved (what the editor's modal does after its jobs).
  notifySaved(report: TagReport): void;
}

const defaultDeps: TagFixDeps = {
  read: (refs) => api.localTagsRead(refs),
  write: (job, edits) => api.localTagsWrite(job, edits),
  restore: (ref) => api.localTagsRestore(ref),
  onProgress: (handler) => listen<TagProgress>(LOCAL_TAGS_PROGRESS_EVENT, (event) => handler(event.payload)),
  newJob: () => `fix-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`,
  notifySaved: (report) => tagEditor.notifySaved(report),
};

export function createTagFix(deps: TagFixDeps = defaultDeps) {
  let phase = $state<FixPhase>("closed");
  let issue = $state.raw<TagHealthIssue | null>(null);
  /// The names of the files listed, read a page at a time.
  const files = createFileNames((refs) => deps.read(refs));
  let shown = $state(FILES_FIRST);
  let progress = $state<{ done: number; total: number; waiting: boolean } | null>(null);
  let jobError = $state("");
  let saved = $state.raw<TrackRef[]>([]);
  let failed = $state.raw<TagFailure[]>([]);
  let restored = $state.raw<TrackRef[]>([]);
  let restoreErrors = $state.raw<Record<string, string>>({});
  let restoring = $state("");
  let run = 0;
  let unlisten: (() => void) | null = null;

  const edits = $derived(issue?.fix?.edits ?? []);

  function stopListening() {
    unlisten?.();
    unlisten = null;
  }

  function reset() {
    run += 1;
    stopListening();
    phase = "closed";
    issue = null;
    files.clear();
    shown = FILES_FIRST;
    progress = null;
    jobError = "";
    saved = [];
    failed = [];
    restored = [];
    restoreErrors = {};
    restoring = "";
  }

  /// Opens the dialog for an issue that has a fix.
  function open(next: TagHealthIssue) {
    if (phase === "saving" || !next.fix || next.fix.edits.length === 0) return;
    reset();
    issue = next;
    phase = "confirm";
    void files.load(next.fix.edits.slice(0, FILES_FIRST).map((edit) => edit.ref));
  }

  function close() {
    if (phase === "saving") return;
    reset();
  }

  /// Lists more of the files the fix touches.
  function showMore() {
    shown = Math.min(edits.length, shown + FILES_MORE);
    void files.load(edits.slice(0, shown).map((edit) => edit.ref));
  }

  async function runJob(list: TagEdit[]) {
    jobError = "";
    progress = { done: 0, total: list.length, waiting: false };
    phase = "saving";
    const job = deps.newJob();
    const mine = run;
    try {
      unlisten = await deps.onProgress((event) => {
        if (event.job === job) progress = { done: event.done, total: event.total, waiting: event.waiting };
      });
    } catch {
      unlisten = null;
    }
    try {
      const report = await deps.write(job, list);
      if (mine !== run) return;
      const savedNow = new Set(report.saved);
      saved = [...saved.filter((ref) => !savedNow.has(ref)), ...report.saved];
      failed = report.failed;
      phase = "report";
      if (report.saved.length > 0) deps.notifySaved(report);
      void files.load(report.failed.map((failure) => failure.ref).slice(0, FILES_FIRST));
    } catch (error) {
      if (mine !== run) return;
      // A refused job (busy, too many files) wrote nothing: back to the confirmation, with the reason.
      const code = refusalCode(error);
      jobError = code || errorMessage(error);
      phase = failed.length > 0 ? "report" : "confirm";
    } finally {
      if (mine === run) {
        stopListening();
        progress = null;
      }
    }
  }

  /// Confirmed: writes the fix's own edits, unchanged.
  async function apply() {
    const fix = issue?.fix;
    if (phase !== "confirm" || !fix || fix.edits.length === 0) return;
    await runJob(fix.edits);
  }

  /// Runs the files that failed again, with the same edits.
  async function retry() {
    const fix = issue?.fix;
    if (phase !== "report" || !fix || failed.length === 0) return;
    const again = new Set(failed.map((failure) => failure.ref));
    await runJob(fix.edits.filter((edit) => again.has(edit.ref)));
  }

  async function restore(ref: TrackRef) {
    if (restoring !== "") return;
    restoring = ref;
    restoreErrors = { ...restoreErrors, [ref]: "" };
    const mine = run;
    try {
      const done = await deps.restore(ref);
      if (mine !== run) return;
      restored = [...restored, ref];
      saved = saved.includes(ref) ? saved : [...saved, ref];
      failed = failed.filter((failure) => failure.ref !== ref);
      deps.notifySaved({ job: "", saved: [ref], failed: [], favorites_moved: done.favorites_moved, album_moves: [] });
    } catch (error) {
      if (mine !== run) return;
      restoreErrors = { ...restoreErrors, [ref]: refusalCode(error) || "other" };
    } finally {
      if (mine === run) restoring = "";
    }
  }

  return {
    get phase() {
      return phase;
    },
    get issue() {
      return issue;
    },
    get edits() {
      return edits;
    },
    get names() {
      return files.names;
    },
    get shown() {
      return shown;
    },
    get progress() {
      return progress;
    },
    get jobError() {
      return jobError;
    },
    get saved() {
      return saved;
    },
    get failed() {
      return failed;
    },
    get restored() {
      return restored;
    },
    get restoreErrors() {
      return restoreErrors;
    },
    get restoring() {
      return restoring;
    },
    open,
    close,
    showMore,
    apply,
    retry,
    restore,
  };
}

export type TagFix = ReturnType<typeof createTagFix>;
