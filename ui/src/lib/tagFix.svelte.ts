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
import { mergeEdits, startingPicks, tidyEdits } from "./tagFixView";
import { issueKey } from "./tagHealthIssues";

/// The tag health dialog's state (V2-D40). It shows the exact change first, old value beside
/// new, and writes nothing until the user confirms; then it runs the edits through T38's job
/// (`local_tags_write`) and shows the job's report with the editor's words (`tagFailure.ts`).
/// `TagFixDialog.svelte` is the one view of it, in four modes:
///
/// - `fix`: one issue's one-click fix, its own `edits` unchanged;
/// - `review`: the fixes of many issues, each with a tick;
/// - `compilations`: the albums that look like compilations, each with a tick;
/// - `tidy`: *Tidy genres*, where the user picks each value's genres.

export type FixPhase = "closed" | "confirm" | "saving" | "report";
export type FixMode = "fix" | "review" | "compilations" | "tidy";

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
  let mode = $state<FixMode>("fix");
  let issues = $state.raw<TagHealthIssue[]>([]);
  /// The issues left out of `review` and `compilations`, by `issueKey`.
  const unticked = new SvelteSet<string>();
  /// *Tidy genres*: the genres picked for each value, in the issue's order of values.
  let picks = $state.raw<string[][]>([]);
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
    if (mode === "tidy") return tidyEdits(issues[0]?.values ?? [], picks);
    // One fix is the fix's own array: nothing mapped, filtered or rebuilt.
    if (ticked.length === 1) return ticked[0].fix?.edits ?? [];
    return mergeEdits(ticked.map((issue) => issue.fix?.edits ?? []));
  });

  /// Files the fixes leave out because their identity depends on their tags.
  const skipped = $derived(mode === "tidy" ? 0 : ticked.reduce((sum, issue) => sum + (issue.fix?.skipped_meta ?? 0), 0));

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
    picks = [];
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

  function begin(next: FixMode, list: TagHealthIssue[], refs: TrackRef[]) {
    reset();
    mode = next;
    issues = list;
    phase = "confirm";
    void readNow(refs);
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

  /// Opens the dialog for an issue that has a fix.
  function open(issue: TagHealthIssue) {
    if (phase === "saving" || !issue.fix || !hasFix(issue)) return;
    begin("fix", [issue], issue.fix.edits.map((edit) => edit.ref));
  }

  /// Opens it on many issues' fixes, all ticked.
  function openAll(next: "review" | "compilations", list: readonly TagHealthIssue[]) {
    const fixable = list.filter(hasFix);
    if (phase === "saving" || fixable.length === 0) return;
    const refs = new Set(fixable.flatMap((issue) => issue.fix?.edits.map((edit) => edit.ref) ?? []));
    begin(next, fixable, [...refs]);
  }

  /// Opens *Tidy genres* on the several-genres issue, each value with its starting picks.
  function openTidy(issue: TagHealthIssue) {
    if (phase === "saving" || issue.values.length === 0) return;
    begin("tidy", [issue], [...issue.files]);
    picks = issue.values.map(startingPicks);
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

  /// Picks or drops one genre of the value at `index`.
  function togglePick(index: number, name: string) {
    if (phase !== "confirm" || !picks[index]) return;
    const own = picks[index];
    const next = own.includes(name) ? own.filter((genre) => genre !== name) : [...own, name];
    picks = picks.map((list, at) => (at === index ? next : list));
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

  /// Confirmed: writes the edits.
  async function apply() {
    if (phase !== "confirm" || edits.length === 0) return;
    await runJob(edits);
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
    get mode() {
      return mode;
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
    get picks() {
      return picks;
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
    open,
    openAll,
    openTidy,
    close,
    toggle,
    togglePick,
    apply,
    retry,
    restore,
  };
}

export type TagFix = ReturnType<typeof createTagFix>;
