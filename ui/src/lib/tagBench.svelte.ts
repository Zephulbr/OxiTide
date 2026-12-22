import { SvelteSet } from "svelte/reactivity";
import { api, type IndexedTags, type PickedCover, type TagEdit, type TagHealthIssue } from "./api";
import type { TrackRef } from "./refs";
import {
  albumRows,
  alreadyRight,
  editsOf,
  modeOf,
  optionsOf,
  rowsOf,
  startingChoice,
  startingOff,
  targetOf,
  type BenchChoice,
  type BenchMode,
  type BenchOption,
  type BenchRow,
} from "./tagBench";
import { startingPicks, tidyEdits } from "./tagFixView";
import { issueKey } from "./tagHealthIssues";

/// The one open row of the tag health page (V2-D40): what it is about, what its files say now,
/// the user's choice and the rows left out. `tagBench.ts` has the rules; the page's `TagFix`
/// runs the job. Opening another row closes this one.

/// The key of the row that stands for every likely compilation.
export const ALBUMS_KEY = "albums";

export interface TagBenchDeps {
  /// What the index knows of the files: names, albums, covers and old values.
  read(refs: TrackRef[]): Promise<IndexedTags[]>;
  /// The computer's own file dialog; `null` when it is cancelled.
  pickCover(): Promise<PickedCover | null>;
}

const defaultDeps: TagBenchDeps = {
  read: (refs) => api.localTagsIndexed(refs),
  pickCover: () => api.localTagsPickCover(),
};

const NOTHING: BenchChoice = { pick: null, other: false, typed: "", own: {}, cover: "folder", picked: null };

export function createTagBench(deps: TagBenchDeps = defaultDeps) {
  /// The open row's key: an `issueKey`, or `ALBUMS_KEY`; empty with none open.
  let key = $state("");
  let issue = $state.raw<TagHealthIssue | null>(null);
  let hints = $state.raw<readonly TagHealthIssue[]>([]);
  let now = $state.raw<ReadonlyMap<TrackRef, IndexedTags>>(new Map());
  let loaded = $state(false);
  let choice = $state.raw<BenchChoice>(NOTHING);
  /// *Several genres*: the genres picked for each value, in the issue's order of values.
  let picks = $state.raw<string[][]>([]);
  /// The rows left out, by their key.
  const off = new SvelteSet<string>();
  let run = 0;

  const mode = $derived<BenchMode>(key === ALBUMS_KEY ? "albums" : issue ? modeOf(issue, now) : "locked");
  const options = $derived<BenchOption[]>(issue && mode === "pick" ? optionsOf(issue) : []);
  const rows = $derived.by((): BenchRow[] => {
    if (key === ALBUMS_KEY) return albumRows(hints);
    return issue && loaded ? rowsOf(issue, now, choice) : [];
  });
  /// The rows that can be ticked, and those that are.
  const changeable = $derived(rows.filter((row) => row.locked === null));
  const on = $derived(changeable.filter((row) => !off.has(row.key)));
  const target = $derived(issue ? targetOf(issue, mode, choice) : null);
  const already = $derived(issue && loaded && target !== null ? alreadyRight(issue, rows) : 0);
  const edits = $derived.by((): TagEdit[] => {
    if (mode === "genres") return tidyEdits(issue?.values ?? [], picks);
    return editsOf(changeable, off);
  });

  function close() {
    run += 1;
    key = "";
    issue = null;
    hints = [];
    now = new Map();
    loaded = false;
    choice = NOTHING;
    picks = [];
    off.clear();
  }

  function setOff(keys: readonly string[]) {
    off.clear();
    for (const row of keys) off.add(row);
  }

  async function read(entry: TagHealthIssue): Promise<boolean> {
    run += 1;
    const mine = run;
    // A fix can change files the issue does not list: numbering a disc in order moves its others.
    const refs = new Set([...entry.files, ...(entry.fix?.edits ?? []).map((edit) => edit.ref)]);
    let files: IndexedTags[] = [];
    try {
      files = await deps.read([...refs]);
    } catch {
      // The files stay unnamed; the check's own edits can still be written.
    }
    if (mine !== run) return false;
    now = new Map(files.map((file) => [file.ref, file]));
    loaded = true;
    return true;
  }

  /// Opens an issue's row, with the check's own answer chosen where it has one.
  async function open(entry: TagHealthIssue) {
    close();
    key = issueKey(entry);
    issue = entry;
    picks = entry.kind === "several_genres" ? entry.values.map(startingPicks) : [];
    if (!(await read(entry))) return;
    choice = startingChoice(entry, now);
    setOff(startingOff(entry, rowsOf(entry, now, choice)));
  }

  /// Opens the row of the likely compilations.
  function openAlbums(list: readonly TagHealthIssue[]) {
    close();
    key = ALBUMS_KEY;
    hints = list;
    loaded = true;
  }

  /// The report was read again: the open row takes its new files and keeps the choice, or
  /// closes when its issue is gone.
  async function sync(issues: readonly TagHealthIssue[], compilations: readonly TagHealthIssue[]) {
    if (key === "") return;
    if (key === ALBUMS_KEY) {
      if (compilations.length === 0) close();
      else hints = compilations;
      return;
    }
    const next = issues.find((entry) => issueKey(entry) === key);
    if (!next) {
      close();
      return;
    }
    if (next === issue) return;
    if (!loaded) {
      // Still opening: it opens on the new report instead, with its own starting choice.
      await open(next);
      return;
    }
    // The picks go by the value's place in the list.
    const same = JSON.stringify(next.values) === JSON.stringify(issue?.values);
    issue = next;
    if (next.kind === "several_genres" && !same) picks = next.values.map(startingPicks);
    if (!(await read(next))) return;
    if (choice.pick !== null && !optionsOf(next).some((option) => option.value === choice.pick)) {
      choice = startingChoice(next, now);
    }
  }

  function choose(next: Partial<BenchChoice>, keepRows = false) {
    choice = { ...choice, ...next };
    if (!keepRows) off.clear();
  }

  function toggle(row: string) {
    if (off.has(row)) off.delete(row);
    else off.add(row);
  }

  return {
    get key() {
      return key;
    },
    get issue() {
      return issue;
    },
    get mode() {
      return mode;
    },
    get loaded() {
      return loaded;
    },
    get now() {
      return now;
    },
    get options() {
      return options;
    },
    get choice() {
      return choice;
    },
    get picks() {
      return picks;
    },
    get target() {
      return target;
    },
    get rows() {
      return rows;
    },
    /// The rows that can change, and those ticked.
    get total() {
      return changeable.length;
    },
    get ticked() {
      return on.length;
    },
    get already() {
      return already;
    },
    get edits() {
      return edits;
    },
    isOff: (row: string) => off.has(row),
    open,
    openAlbums,
    sync,
    close,
    toggle,
    /// Ticks every row, or none when all are.
    toggleAll() {
      if (on.length === changeable.length) setOff(changeable.map((row) => row.key));
      else off.clear();
    },
    /// Picks a value found. The rows change with it, so all of them are in again.
    pick(value: string) {
      choose({ pick: value, other: false });
    },
    /// Takes the typed value instead.
    pickOther() {
      choose({ pick: null, other: true });
    },
    type(text: string) {
      choose({ typed: text }, true);
    },
    typeOwn(ref: string, text: string) {
      choose({ own: { ...choice.own, [ref]: text } }, true);
    },
    pickFolder() {
      choose({ cover: "folder" });
    },
    /// Asks for an image; cancelled, the choice stays as it was.
    async pickImage() {
      const mine = run;
      const picked = await deps.pickCover();
      if (picked && mine === run) choose({ cover: "file", picked });
    },
    /// Picks or drops one genre of the value at `index`.
    togglePick(index: number, name: string) {
      if (!picks[index]) return;
      picks = picks.map((list, at) => {
        if (at !== index) return list;
        return list.includes(name) ? list.filter((genre) => genre !== name) : [...list, name];
      });
    },
  };
}

export type TagBench = ReturnType<typeof createTagBench>;
