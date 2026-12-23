import {
  api,
  type IndexedTags,
  type TagEdit,
  type TagFailure,
  type TagHealthIssue,
  type TagReport,
  type TagRestored,
} from "./api";
import { errorMessage } from "./errors";
import { SvelteSet } from "svelte/reactivity";
import type { TrackRef } from "./refs";
import { refusalCode, tagEditor } from "./tagEditor.svelte";
import { mergeEdits } from "./tagFixView";
import { tagJobs, type Names, type TagJobs } from "./tagJobs.svelte";
import { issueKey } from "./tagHealthIssues";

/// The tag health dialog's state (V2-D40). *Review fixes* (`openAll`): the check's fixes of many
/// issues with a tick each. The dialog shows every change, old value beside new, writes nothing
/// until the user confirms, and then shows the job's report in the editor's words
/// (`tagFailure.ts`). It also opens on the files that an open row's job could not save
/// (`showFailed`). What it writes goes through the page's one line of jobs (`tagJobs`).

export type FixPhase = "closed" | "confirm" | "saving" | "report";

export interface TagFixDeps {
  /// What the index knows of the files: their names, albums and old values.
  read(refs: TrackRef[]): Promise<IndexedTags[]>;
  restore(ref: TrackRef): Promise<TagRestored>;
  /// Tells the Local views the files were saved (what the editor's modal does after its jobs).
  notifySaved(report: TagReport): void;
}

const defaultDeps: TagFixDeps = {
  read: (refs) => api.localTagsIndexed(refs),
  restore: (ref) => api.localTagsRestore(ref),
  notifySaved: (report) => tagEditor.notifySaved(report),
};

const hasFix = (issue: TagHealthIssue) => (issue.fix?.edits.length ?? 0) > 0;

export function createTagFix(deps: TagFixDeps = defaultDeps, jobs: Pick<TagJobs, "send"> = tagJobs) {
  let phase = $state<FixPhase>("closed");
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

  const ticked = $derived(issues.filter((issue) => !unticked.has(issueKey(issue))));

  /// What *Apply* writes.
  const edits = $derived.by((): TagEdit[] => {
    // One fix is the fix's own array: nothing mapped, filtered or rebuilt.
    if (ticked.length === 1) return ticked[0].fix?.edits ?? [];
    return mergeEdits(ticked.map((issue) => issue.fix?.edits ?? []));
  });

  /// Files the fixes leave out because their identity depends on their tags.
  const skipped = $derived(ticked.reduce((sum, issue) => sum + (issue.fix?.skipped_meta ?? 0), 0));

  function reset() {
    run += 1;
    phase = "closed";
    issues = [];
    unticked.clear();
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
    const mine = run;
    try {
      const report = await jobs.send(list, (next) => {
        if (mine === run) progress = next;
      });
      if (mine !== run) return;
      const savedNow = new Set(report.saved);
      saved = [...saved.filter((ref) => !savedNow.has(ref)), ...report.saved];
      failed = report.failed;
      phase = "report";
    } catch (error) {
      if (mine !== run) return;
      // A refused job (busy, too many files) wrote nothing: back to the confirmation, with the reason.
      const code = refusalCode(error);
      jobError = code || errorMessage(error);
      phase = failed.length > 0 ? "report" : "confirm";
    } finally {
      if (mine === run) progress = null;
    }
  }

  /// Confirmed: writes the edits.
  async function apply() {
    if (phase !== "confirm" || edits.length === 0) return;
    await runJob(edits);
  }

  /// Opens the report on a row's job that could not save every file; `names` is what the row
  /// knows of them. A report still on show takes the new one in.
  function showFailed(report: TagReport, list: TagEdit[], names: Names) {
    if (phase !== "report") {
      if (phase !== "closed") return;
      reset();
      phase = "report";
      nowLoaded = true;
    }
    saved = [...saved, ...report.saved];
    failed = [...failed, ...report.failed];
    ran = [...ran, ...list];
    now = new Map([...now, ...names]);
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
    showFailed,
    close,
    toggle,
    apply,
    retry,
    restore,
  };
}

export type TagFix = ReturnType<typeof createTagFix>;

/// The page's one dialog. A failure of a job that ended after the page was left waits here.
export const tagFix: TagFix = createTagFix();
