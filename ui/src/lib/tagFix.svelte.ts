import { listen } from "@tauri-apps/api/event";
import {
  api,
  LOCAL_TAGS_PROGRESS_EVENT,
  type IndexedTags,
  type TagEdit,
  type TagFailure,
  type TagHealthIssue,
  type TagProgress,
  type TagReport,
  type TagRestored,
} from "./api";
import { errorMessage } from "./errors";
import { SvelteSet } from "svelte/reactivity";
import type { TrackRef } from "./refs";
import { refusalCode, tagEditor } from "./tagEditor.svelte";
import { mergeEdits } from "./tagFixView";
import { issueKey } from "./tagHealthIssues";

/// Tag health's writes (V2-D40): the page's one job at a time, through the tag editor's job
/// (`local_tags_write`), and its report in the editor's words (`tagFailure.ts`). Two ways in:
///
/// - `write`: the open row's edits, already on show there. The row says how it goes, and
///   `TagFixDialog.svelte` opens only when a file failed;
/// - `openAll`: *Review fixes*, the check's fixes of many issues with a tick each. Its dialog
///   shows every change, old value beside new, and writes nothing until the user confirms.

export type FixPhase = "closed" | "confirm" | "saving" | "report";

export interface TagFixDeps {
  /// What the index knows of the files: their names, albums and old values.
  read(refs: TrackRef[]): Promise<IndexedTags[]>;
  write(job: string, edits: TagEdit[]): Promise<TagReport>;
  restore(ref: TrackRef): Promise<TagRestored>;
  /// Listens for the job's progress; resolves to the unlisten function.
  onProgress(handler: (progress: TagProgress) => void): Promise<() => void>;
  newJob(): string;
  /// Tells the Local views the files were saved (what the editor's modal does after its jobs).
  notifySaved(report: TagReport): void;
}

const defaultDeps: TagFixDeps = {
  read: (refs) => api.localTagsIndexed(refs),
  write: (job, edits) => api.localTagsWrite(job, edits),
  restore: (ref) => api.localTagsRestore(ref),
  onProgress: (handler) => listen<TagProgress>(LOCAL_TAGS_PROGRESS_EVENT, (event) => handler(event.payload)),
  newJob: () => `fix-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`,
  notifySaved: (report) => tagEditor.notifySaved(report),
};

const hasFix = (issue: TagHealthIssue) => (issue.fix?.edits.length ?? 0) > 0;

export function createTagFix(deps: TagFixDeps = defaultDeps) {
  let phase = $state<FixPhase>("closed");
  /// The job is an open row's: no dialog unless a file fails.
  let inline = $state(false);
  let issues = $state.raw<TagHealthIssue[]>([]);
  /// The issues left out, by `issueKey`.
  const unticked = new SvelteSet<string>();
  let now = $state.raw<ReadonlyMap<TrackRef, IndexedTags>>(new Map());
  let nowLoaded = $state(false);
  let progress = $state<{ done: number; total: number; waiting: boolean } | null>(null);
  let jobError = $state("");
  /// The edits of the last job, for *Retry*.
  let ran: TagEdit[] = [];
  let saved = $state.raw<TrackRef[]>([]);
  let failed = $state.raw<TagFailure[]>([]);
  let restored = $state.raw<TrackRef[]>([]);
  let restoreErrors = $state.raw<Record<string, string>>({});
  let restoring = $state("");
  let run = 0;
  let unlisten: (() => void) | null = null;

  const ticked = $derived(issues.filter((issue) => !unticked.has(issueKey(issue))));

  /// What *Apply* writes.
  const edits = $derived.by((): TagEdit[] => {
    // One fix is the fix's own array: nothing mapped, filtered or rebuilt.
    if (ticked.length === 1) return ticked[0].fix?.edits ?? [];
    return mergeEdits(ticked.map((issue) => issue.fix?.edits ?? []));
  });

  /// Files the fixes leave out because their identity depends on their tags.
  const skipped = $derived(ticked.reduce((sum, issue) => sum + (issue.fix?.skipped_meta ?? 0), 0));

  function stopListening() {
    unlisten?.();
    unlisten = null;
  }

  function reset() {
    run += 1;
    stopListening();
    phase = "closed";
    issues = [];
    unticked.clear();
    inline = false;
    now = new Map();
    nowLoaded = false;
    progress = null;
    jobError = "";
    ran = [];
    saved = [];
    failed = [];
    restored = [];
    restoreErrors = {};
    restoring = "";
  }

  /// The old values, all at once: the index answers for hundreds of files in milliseconds.
  /// Without them the dialog still shows every new value.
  async function readNow(refs: TrackRef[]) {
    const mine = run;
    let files: IndexedTags[] = [];
    try {
      files = await deps.read(refs);
    } catch {
      // The files stay unnamed and their old values unknown; the view words both.
    }
    if (mine !== run) return;
    now = new Map(files.map((file) => [file.ref, file]));
    nowLoaded = true;
  }

  /// Opens the dialog on many issues' fixes, all ticked.
  function openAll(list: readonly TagHealthIssue[]) {
    const fixable = list.filter(hasFix);
    if (phase === "saving" || fixable.length === 0) return;
    const refs = new Set(fixable.flatMap((issue) => issue.fix?.edits.map((edit) => edit.ref) ?? []));
    reset();
    issues = fixable;
    phase = "confirm";
    void readNow([...refs]);
  }

  function close() {
    if (phase === "saving") return;
    reset();
  }

  function toggle(issue: TagHealthIssue) {
    if (phase !== "confirm") return;
    const key = issueKey(issue);
    if (unticked.has(key)) unticked.delete(key);
    else unticked.add(key);
  }

  async function runJob(list: TagEdit[]) {
    jobError = "";
    ran = list;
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
    } catch (error) {
      if (mine !== run) return;
      // A refused job (busy, too many files) wrote nothing: back to where it came from, with the reason.
      const code = refusalCode(error);
      jobError = code || errorMessage(error);
      phase = failed.length > 0 ? "report" : inline ? "closed" : "confirm";
    } finally {
      if (mine === run) {
        stopListening();
        progress = null;
      }
    }
  }

  /// Confirmed: writes the edits.
  async function apply() {
    if (phase !== "confirm" || edits.length === 0) return;
    await runJob(edits);
  }

  /// Writes an open row's edits; `names` is what the row knows of the files. Answers whether
  /// every file was saved. A refused job leaves its reason in `jobError`; a file that failed
  /// opens the dialog with the report.
  async function write(list: TagEdit[], names: ReadonlyMap<TrackRef, IndexedTags>): Promise<boolean> {
    if (phase === "saving" || list.length === 0) return false;
    reset();
    inline = true;
    now = names;
    nowLoaded = true;
    await runJob(list);
    if (phase !== "report" || failed.length > 0) return false;
    reset();
    return true;
  }

  /// Forgets a refused job's reason (another row was opened, or the choice changed).
  function clearError() {
    if (phase === "closed") jobError = "";
  }

  /// Runs the files that failed again, with the same edits.
  async function retry() {
    if (phase !== "report" || failed.length === 0) return;
    const again = new Set(failed.map((failure) => failure.ref));
    await runJob(ran.filter((edit) => again.has(edit.ref)));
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
    /// Whether the dialog is on show: an open row's job needs it only for its failures.
    get shown() {
      return phase !== "closed" && (!inline || phase === "report" || failed.length > 0);
    },
    /// Whether an open row's job is running.
    get writing() {
      return inline && phase === "saving";
    },
    get issues() {
      return issues;
    },
    get tickedCount() {
      return ticked.length;
    },
    get edits() {
      return edits;
    },
    get skipped() {
      return skipped;
    },
    get now() {
      return now;
    },
    get nowLoaded() {
      return nowLoaded;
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
    isTicked: (issue: TagHealthIssue) => !unticked.has(issueKey(issue)),
    openAll,
    write,
    clearError,
    close,
    toggle,
    apply,
    retry,
    restore,
  };
}

export type TagFix = ReturnType<typeof createTagFix>;
