import { listen } from "@tauri-apps/api/event";
import {
  api,
  LOCAL_TAGS_PROGRESS_EVENT,
  type LocalTags,
  type PickedCover,
  type TagChange,
  type TagEdit,
  type TagFailure,
  type TagProgress,
  type TagReport,
  type TagRestored,
  type TagValues,
} from "./api";
import { errorMessage } from "./errors";
import type { MessageKey } from "./i18n.svelte";
import { LOCAL_SOURCE, libraryErrorMessage } from "./localLibrary";
import { refSource, type TrackRef } from "./refs";

/// The tag editor (V2-D39): the modal's state, with its backend injected. `TagEditor.svelte` is
/// the one view of it; anything may open it with `tagEditor.open(refs, options)`.

/// The embedded cover above which the editor warns (V2-D39). The image is never resized.
export const COVER_WARN_BYTES = 2 * 1024 * 1024;

/// The fields of the form, in the order the modal shows them.
export const FIELDS = [
  "title",
  "artists",
  "album",
  "albumArtist",
  "trackNumber",
  "trackTotal",
  "discNumber",
  "discTotal",
  "year",
  "genres",
  "composer",
  "compilation",
  "comment",
] as const;
export type FieldKey = (typeof FIELDS)[number];

const TEXT_FIELDS = ["title", "album", "albumArtist", "year", "composer", "comment"] as const;
const NUMBER_FIELDS = ["trackNumber", "trackTotal", "discNumber", "discTotal"] as const;
const LIST_FIELDS = ["artists", "genres"] as const;

type TextKey = (typeof TEXT_FIELDS)[number];
type NumberKey = (typeof NUMBER_FIELDS)[number];
type ListKey = (typeof LIST_FIELDS)[number];

/// What the form holds: text and numbers as the user typed them, lists as names.
export interface FormValues {
  title: string;
  artists: string[];
  album: string;
  albumArtist: string;
  trackNumber: string;
  trackTotal: string;
  discNumber: string;
  discTotal: string;
  year: string;
  genres: string[];
  composer: string;
  compilation: boolean;
  comment: string;
}

/// A field across the files being edited: one value they share, or several.
export type Shared<T> = { mixed: false; value: T } | { mixed: true };

const EMPTY_FORM: FormValues = {
  title: "",
  artists: [],
  album: "",
  albumArtist: "",
  trackNumber: "",
  trackTotal: "",
  discNumber: "",
  discTotal: "",
  year: "",
  genres: [],
  composer: "",
  compilation: false,
  comment: "",
};

/// A form value of one file's tags.
export function valuesOf(tags: TagValues): FormValues {
  const number = (value: number | null) => (value === null ? "" : String(value));
  return {
    title: tags.title ?? "",
    artists: [...tags.artists],
    album: tags.album ?? "",
    albumArtist: tags.album_artist ?? "",
    trackNumber: number(tags.track_number),
    trackTotal: number(tags.track_total),
    discNumber: number(tags.disc_number),
    discTotal: number(tags.disc_total),
    year: tags.year ?? "",
    genres: [...tags.genres],
    composer: tags.composer ?? "",
    compilation: tags.compilation,
    comment: tags.comment ?? "",
  };
}

function sameValue(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

/// What each field shows across `forms`: the shared value, or `mixed` when the files differ.
export function sharedValues(forms: readonly FormValues[]): { [K in FieldKey]: Shared<FormValues[K]> } {
  const result: Record<string, Shared<unknown>> = {};
  for (const key of FIELDS) {
    const first = forms[0]?.[key] ?? EMPTY_FORM[key];
    const same = forms.every((form) => sameValue(form[key], first));
    result[key] = same ? { mixed: false, value: first } : { mixed: true };
  }
  return result as { [K in FieldKey]: Shared<FormValues[K]> };
}

/// The track number and total of each file when the list is numbered in order: 1 to n, or, when
/// the files carry more than one disc number, 1 to n within each disc (the order of the list is
/// kept inside a disc). A file with no disc number joins disc 1 when the files have discs.
export function numberInOrder(
  files: readonly { ref: TrackRef; disc: number | null }[],
): Map<TrackRef, { number: number; total: number }> {
  const discs = new Set(files.map((file) => file.disc).filter((disc): disc is number => disc !== null));
  const groupOf = (disc: number | null) => (discs.size > 1 ? (disc ?? 1) : 0);
  const groups = new Map<number, TrackRef[]>();
  for (const file of files) {
    const key = groupOf(file.disc);
    groups.set(key, [...(groups.get(key) ?? []), file.ref]);
  }
  const numbered = new Map<TrackRef, { number: number; total: number }>();
  for (const refs of groups.values()) {
    refs.forEach((ref, index) => numbered.set(ref, { number: index + 1, total: refs.length }));
  }
  return numbered;
}

/// A whole number from 1 to 65535, `null` when empty, `"invalid"` otherwise.
export function parseNumber(text: string): number | null | "invalid" {
  const trimmed = text.trim();
  if (trimmed === "") return null;
  if (!/^\d{1,5}$/.test(trimmed)) return "invalid";
  const value = Number(trimmed);
  return value >= 1 && value <= 65535 ? value : "invalid";
}

/// A 4-digit year or a real date like `2019-05-01` (what the writer takes).
export function validDate(text: string): boolean {
  const trimmed = text.trim();
  if (/^\d{4}$/.test(trimmed)) return Number(trimmed) >= 1000;
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(trimmed);
  if (!match) return false;
  const [year, month, day] = [Number(match[1]), Number(match[2]), Number(match[3])];
  if (year < 1000 || month < 1 || month > 12) return false;
  const days = new Date(Date.UTC(year, month, 0)).getUTCDate();
  return day >= 1 && day <= days;
}

/// Where the new cover comes from; `untouched` leaves the files' covers alone.
export type CoverChoice =
  | { kind: "untouched" }
  | { kind: "picked"; picked: PickedCover }
  | { kind: "folder" }
  | { kind: "remove" };

/// The modal's phase: reading the files, the form, the job running, or its report.
export type Phase = "closed" | "reading" | "editing" | "saving" | "report";

export interface OpenOptions {
  /// "album" titles the modal "Edit album tags"; the refs are the album's tracks in album order.
  kind?: "tracks" | "album";
  /// A change the form starts with, its fields marked touched (T40's *Fix…*). A cover can be
  /// `{set: {source: "folder"}}` or `{clear: true}`; a picked image has no token before the
  /// picker runs, so a `file` source is ignored.
  prefill?: TagChange;
}

export interface TagEditorDeps {
  read(refs: TrackRef[]): Promise<LocalTags[]>;
  pickCover(): Promise<PickedCover | null>;
  write(job: string, edits: TagEdit[]): Promise<TagReport>;
  restore(ref: TrackRef): Promise<TagRestored>;
  /// Listens for the job's progress; resolves to the unlisten function.
  onProgress(handler: (progress: TagProgress) => void): Promise<() => void>;
  newJob(): string;
}

const defaultDeps: TagEditorDeps = {
  read: (refs) => api.localTagsRead(refs),
  pickCover: () => api.localTagsPickCover(),
  write: (job, edits) => api.localTagsWrite(job, edits),
  restore: (ref) => api.localTagsRestore(ref),
  onProgress: (handler) => listen<TagProgress>(LOCAL_TAGS_PROGRESS_EVENT, (event) => handler(event.payload)),
  newJob: () => `tags-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`,
};

/// The code of a refusal like `"busy: another tag job is running"`.
export function refusalCode(error: unknown): string {
  const text = String(error instanceof Error ? error.message : error);
  const match = /^([a-z_]+):/.exec(text);
  return match ? match[1] : "";
}

export function createTagEditor(deps: TagEditorDeps = defaultDeps) {
  let phase = $state<Phase>("closed");
  let kind = $state<"tracks" | "album">("tracks");
  let files = $state.raw<LocalTags[]>([]);
  let readError = $state("");
  let values = $state<FormValues>({ ...EMPTY_FORM, artists: [], genres: [] });
  let shared = $state.raw<{ [K in FieldKey]: Shared<FormValues[K]> }>(sharedValues([]));
  let touched = $state<Record<string, boolean>>({});
  let numbering = $state(false);
  let cover = $state.raw<CoverChoice>({ kind: "untouched" });
  let coverError = $state("");
  let progress = $state<{ done: number; total: number; waiting: boolean } | null>(null);
  let jobError = $state("");
  let saved = $state.raw<TrackRef[]>([]);
  let failed = $state.raw<TagFailure[]>([]);
  let restored = $state.raw<TrackRef[]>([]);
  let restoreErrors = $state.raw<Record<string, string>>({});
  let restoring = $state("");
  let run = 0;
  let unlisten: (() => void) | null = null;
  let currentJob = "";
  const listeners = new Set<(report: TagReport) => void>();

  /// Tells the listeners files were saved. The modal's own jobs call it; so does anything that
  /// ran a job without the modal (tag health's one-click fix), so the Local views refresh.
  function notifySaved(report: TagReport) {
    for (const listener of listeners) listener(report);
  }

  const editable = $derived(files.filter((file) => file.editable && file.tags !== null));
  const single = $derived(editable.length === 1);

  function stopListening() {
    unlisten?.();
    unlisten = null;
  }

  function reset() {
    run += 1;
    stopListening();
    phase = "closed";
    files = [];
    readError = "";
    values = { ...EMPTY_FORM, artists: [], genres: [] };
    shared = sharedValues([]);
    touched = {};
    numbering = false;
    cover = { kind: "untouched" };
    coverError = "";
    progress = null;
    jobError = "";
    saved = [];
    failed = [];
    restored = [];
    restoreErrors = {};
    restoring = "";
  }

  function applyPrefill(prefill: TagChange) {
    for (const key of FIELDS) {
      const field = prefill[key];
      if (!field) continue;
      touched[key] = true;
      const record = values as unknown as Record<string, unknown>;
      if (field.clear) {
        record[key] = key === "compilation" ? false : (LIST_FIELDS as readonly string[]).includes(key) ? [] : "";
      } else if (NUMBER_FIELDS.includes(key as NumberKey)) {
        record[key] = String(field.set);
      } else {
        record[key] = field.set;
      }
    }
    const front = prefill.frontCover;
    if (front?.clear) cover = { kind: "remove" };
    else if (front?.set?.source === "folder") cover = { kind: "folder" };
  }

  async function open(refs: readonly TrackRef[], options: OpenOptions = {}) {
    const local = refs.filter((ref) => refSource(ref) === LOCAL_SOURCE);
    if (local.length === 0 || phase === "saving") return;
    reset();
    kind = options.kind ?? "tracks";
    phase = "reading";
    const mine = run;
    try {
      const read = await deps.read(local);
      if (mine !== run) return;
      files = read;
      const forms = read
        .filter((file) => file.editable && file.tags !== null)
        .map((file) => valuesOf(file.tags as TagValues));
      shared = sharedValues(forms);
      // The form starts on what the files share; a field they differ on starts empty.
      const start = { ...EMPTY_FORM, artists: [] as string[], genres: [] as string[] };
      for (const key of FIELDS) {
        const field = shared[key];
        if (!field.mixed) (start as Record<string, unknown>)[key] = structuredClone(field.value);
      }
      values = start;
      if (options.prefill) applyPrefill(options.prefill);
      phase = "editing";
    } catch (error) {
      if (mine !== run) return;
      readError = libraryErrorMessage(error instanceof Error ? error.message : String(error));
      phase = "editing";
    }
  }

  function close() {
    if (phase === "saving") return;
    reset();
  }

  /// The form value as shown: a field the files differ on shows empty until it is touched.
  function touch(key: FieldKey) {
    touched[key] = true;
    if (key === "trackNumber" || key === "trackTotal") numbering = false;
  }

  function setText(key: TextKey | NumberKey, value: string) {
    values[key] = value;
    touch(key);
  }

  function setList(key: ListKey, names: string[]) {
    values[key] = names;
    touch(key);
  }

  function setCompilation(value: boolean) {
    values.compilation = value;
    touch("compilation");
  }

  /// Puts a field back to what the files have.
  function undo(key: FieldKey) {
    delete touched[key];
    const field = shared[key];
    const record = values as unknown as Record<string, unknown>;
    record[key] = field.mixed ? EMPTY_FORM[key] : structuredClone(field.value);
    if (key === "trackNumber" || key === "trackTotal") numbering = false;
  }

  function setNumbering(on: boolean) {
    numbering = on;
    if (on) {
      delete touched.trackNumber;
      delete touched.trackTotal;
    }
  }

  async function pickCover() {
    coverError = "";
    try {
      const picked = await deps.pickCover();
      if (picked) cover = { kind: "picked", picked };
    } catch (error) {
      coverError = refusalCode(error) || errorMessage(error);
    }
  }

  function useFolderCover() {
    coverError = "";
    cover = { kind: "folder" };
  }

  function removeCover() {
    coverError = "";
    cover = { kind: "remove" };
  }

  function keepCover() {
    coverError = "";
    cover = { kind: "untouched" };
  }

  /// The problems of the form: a field → the message key of what is wrong.
  const errors = $derived.by(() => {
    const found: Partial<Record<FieldKey, MessageKey>> = {};
    for (const key of NUMBER_FIELDS) {
      if (touched[key] && parseNumber(values[key]) === "invalid") found[key] = "tagEditor.invalid.number";
    }
    if (touched.year && values.year.trim() !== "" && !validDate(values.year)) found.year = "tagEditor.invalid.year";
    for (const key of LIST_FIELDS) {
      if (touched[key] && values[key].some((name) => name.includes(";"))) found[key] = "tagEditor.invalid.separator";
    }
    const effective = (key: NumberKey): number | null | "invalid" | "mixed" => {
      if (touched[key]) return parseNumber(values[key]);
      const field = shared[key];
      return field.mixed ? "mixed" : parseNumber(field.value);
    };
    for (const [numberKey, totalKey] of [
      ["trackNumber", "trackTotal"],
      ["discNumber", "discTotal"],
    ] as const) {
      if (numbering && numberKey === "trackNumber") continue;
      if (found[numberKey] || found[totalKey]) continue;
      const number = effective(numberKey);
      const total = effective(totalKey);
      if (typeof total === "number" && number === null && (touched[numberKey] || touched[totalKey])) {
        found[totalKey] = "tagEditor.invalid.totalNeedsNumber";
      } else if (typeof number === "number" && typeof total === "number" && number > total) {
        found[numberKey] = "tagEditor.invalid.aboveTotal";
      }
    }
    return found;
  });

  const dirty = $derived(
    Object.values(touched).some(Boolean) || numbering || cover.kind !== "untouched",
  );
  const canSave = $derived(
    phase === "editing" && editable.length > 0 && dirty && Object.keys(errors).length === 0,
  );

  const text = (value: string): { set: string } | { clear: true } => {
    const trimmed = value.trim();
    return trimmed === "" ? { clear: true } : { set: trimmed };
  };
  const names = (list: string[]): { set: string[] } | { clear: true } => {
    const kept = list.map((name) => name.trim()).filter((name) => name !== "");
    return kept.length === 0 ? { clear: true } : { set: kept };
  };
  const num = (value: string): { set: number } | { clear: true } => {
    const parsed = parseNumber(value);
    return typeof parsed === "number" ? { set: parsed } : { clear: true };
  };

  /// The change of one file: the touched fields, the cover, and its place in the numbering.
  function changeFor(file: LocalTags, numbered: Map<TrackRef, { number: number; total: number }>): TagChange {
    const change: TagChange = {};
    if (touched.title) change.title = text(values.title);
    if (touched.artists) change.artists = names(values.artists);
    if (touched.album) change.album = text(values.album);
    if (touched.albumArtist) change.albumArtist = text(values.albumArtist);
    if (touched.trackNumber) change.trackNumber = num(values.trackNumber);
    if (touched.trackTotal) change.trackTotal = num(values.trackTotal);
    if (touched.discNumber) change.discNumber = num(values.discNumber);
    if (touched.discTotal) change.discTotal = num(values.discTotal);
    if (touched.year) change.year = text(values.year);
    if (touched.genres) change.genres = names(values.genres);
    if (touched.composer) change.composer = text(values.composer);
    if (touched.compilation) change.compilation = { set: values.compilation };
    if (touched.comment) change.comment = text(values.comment);
    const position = numbering ? numbered.get(file.ref) : undefined;
    if (position) {
      change.trackNumber = { set: position.number };
      change.trackTotal = { set: position.total };
    }
    if (cover.kind === "picked") change.frontCover = { set: { source: "file", token: cover.picked.token } };
    else if (cover.kind === "folder") change.frontCover = { set: { source: "folder" } };
    else if (cover.kind === "remove") change.frontCover = { clear: true };
    return change;
  }

  function editsFor(refs: readonly TrackRef[]): TagEdit[] {
    const numbered = numberInOrder(
      editable.map((file) => ({ ref: file.ref, disc: file.tags?.disc_number ?? null })),
    );
    return editable
      .filter((file) => refs.includes(file.ref))
      .map((file) => ({ ref: file.ref, change: changeFor(file, numbered) }));
  }

  async function runJob(refs: readonly TrackRef[]) {
    const edits = editsFor(refs);
    if (edits.length === 0) return;
    jobError = "";
    progress = { done: 0, total: edits.length, waiting: false };
    phase = "saving";
    currentJob = deps.newJob();
    const job = currentJob;
    const mine = run;
    try {
      unlisten = await deps.onProgress((event) => {
        if (event.job === job) progress = { done: event.done, total: event.total, waiting: event.waiting };
      });
    } catch {
      unlisten = null;
    }
    try {
      const report = await deps.write(job, edits);
      if (mine !== run) return;
      const savedNow = new Set(report.saved);
      saved = [...saved.filter((ref) => !savedNow.has(ref)), ...report.saved];
      failed = report.failed;
      phase = "report";
      if (report.saved.length > 0) notifySaved(report);
    } catch (error) {
      if (mine !== run) return;
      const code = refusalCode(error);
      jobError = code || errorMessage(error);
      if (code === "cover_expired") cover = { kind: "untouched" };
      phase = failed.length > 0 ? "report" : "editing";
    } finally {
      if (mine === run) {
        stopListening();
        progress = null;
      }
    }
  }

  async function save() {
    if (!canSave) return;
    await runJob(editable.map((file) => file.ref));
  }

  /// Runs the job again for the files that failed, with the same change.
  async function retry() {
    if (phase !== "report" || failed.length === 0) return;
    await runJob(failed.map((failure) => failure.ref));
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
      notifySaved({ job: currentJob, saved: [ref], failed: [], favorites_moved: done.favorites_moved, album_moves: [] });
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
    get kind() {
      return kind;
    },
    get files() {
      return files;
    },
    get editable() {
      return editable;
    },
    get single() {
      return single;
    },
    get readError() {
      return readError;
    },
    get values() {
      return values;
    },
    get shared() {
      return shared;
    },
    get touched() {
      return touched;
    },
    get numbering() {
      return numbering;
    },
    get cover() {
      return cover;
    },
    get coverError() {
      return coverError;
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
    get errors() {
      return errors;
    },
    get dirty() {
      return dirty;
    },
    get canSave() {
      return canSave;
    },
    open,
    close,
    setText,
    setList,
    setCompilation,
    undo,
    setNumbering,
    pickCover,
    useFolderCover,
    removeCover,
    keepCover,
    save,
    retry,
    restore,
    notifySaved,
    /// Calls `listener` after a job (or a restore) saved files; returns its unsubscribe.
    onSaved(listener: (report: TagReport) => void) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
}

export type TagEditor = ReturnType<typeof createTagEditor>;

/// The app's one tag editor.
export const tagEditor: TagEditor = createTagEditor();
