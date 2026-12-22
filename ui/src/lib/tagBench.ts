import type { IndexedTags, PickedCover, TagChange, TagEdit, TagHealthIssue, TagHealthKind } from "./api";
import { nameOf } from "./fileNames.svelte";
import { t } from "./i18n.svelte";
import type { ArtRef, TrackRef } from "./refs";
import { parseNumber, validDate } from "./tagEditor.svelte";
import { oldValue, type Now } from "./tagFixView";
import { issueKey, issueTitle, valueText } from "./tagHealthIssues";

/// An open tag health row (V2-D40), as pure rules: from an issue, what its files say now and
/// what the user chose, the rows to show (old value, new value) and the edits to write. Where
/// the choice is the check's own fix, its edits are used as they are; another choice builds the
/// same kind of change. Every value here is a tag value: text only, never a key or a log line.

/// How a row is answered.
/// - `pick`: one of the values found, or (where any value will do) one typed;
/// - `type`: nothing was found, so one value is typed for every file;
/// - `each`: every file has a value of its own, typed;
/// - `set`: the fix as a whole (numbers in order: half of it would double them);
/// - `cover`: the image in the folder, or one from the computer;
/// - `albums`: the albums that look like compilations;
/// - `genres`: the genres each value lists;
/// - `locked`: files the editor leaves alone.
export type BenchMode = "pick" | "type" | "each" | "set" | "cover" | "albums" | "genres" | "locked";

/// The field a kind is about.
const FIELD: Partial<Record<TagHealthKind, keyof TagChange>> = {
  missing_title: "title",
  missing_artist: "artists",
  missing_album: "album",
  missing_year: "year",
  missing_cover: "frontCover",
  missing_track_number: "trackNumber",
  duplicate_track_number: "trackNumber",
  missing_album_artist: "albumArtist",
  inconsistent_album_artist: "albumArtist",
  inconsistent_year: "year",
  inconsistent_genre: "genres",
  inconsistent_disc_total: "discTotal",
  inconsistent_track_total: "trackTotal",
  near_duplicate_album_title: "album",
  near_duplicate_album_artist: "albumArtist",
  near_duplicate_artist: "artists",
  near_duplicate_genre: "genres",
};

export function fieldOf(kind: TagHealthKind): keyof TagChange | null {
  return FIELD[kind] ?? null;
}

const NUMBERS = new Set<keyof TagChange>(["trackNumber", "trackTotal", "discTotal"]);

export function modeOf(issue: TagHealthIssue, now: Now): BenchMode {
  switch (issue.kind) {
    case "not_reliable":
      return "locked";
    case "several_genres":
      return "genres";
    case "maybe_compilation":
      return "albums";
    case "missing_cover":
      return "cover";
    case "missing_title":
      return "each";
    case "missing_track_number":
    case "duplicate_track_number":
      return issue.fix ? "set" : "each";
    case "missing_artist":
    case "missing_album":
    case "missing_year":
    case "missing_album_artist":
      return "type";
    case "inconsistent_track_total": {
      // Discs of different lengths have different totals: no one value is right for all.
      if (issue.fix && issue.fix.value === null) return "set";
      const discs = new Set(issue.files.map((ref) => now.get(ref)?.disc_number ?? 1));
      return discs.size > 1 && !issue.fix ? "each" : "pick";
    }
    default:
      return "pick";
  }
}

/// Whether a value nobody found may be typed beside the ones found: not for a name that is
/// spelled two ways, where the point is to agree on one of them.
export function takesOther(issue: TagHealthIssue): boolean {
  return issue.kind.startsWith("inconsistent_");
}

export interface BenchOption {
  value: string;
  count: number;
}

/// The values to pick from, the commonest first. Spellings that differ only by the space
/// around them are one.
export function optionsOf(issue: TagHealthIssue): BenchOption[] {
  const out = new Map<string, number>();
  for (const { value, count } of issue.values) {
    const text = value?.trim();
    if (text) out.set(text, (out.get(text) ?? 0) + count);
  }
  return [...out].map(([value, count]) => ({ value, count }));
}

/// What the user chose.
export interface BenchChoice {
  /// `pick`: the value; `null` before one is picked.
  pick: string | null;
  /// `pick`: the typed value is the choice instead.
  other: boolean;
  /// The typed value (`type`, or `pick` with `other`).
  typed: string;
  /// `each`: the value typed for a file, by its ref.
  own: Readonly<Record<string, string>>;
  /// `cover`: where the image comes from, and the one chosen.
  cover: "folder" | "file";
  picked: PickedCover | null;
}

/// The choice an issue opens with: the check's own answer where it has one, else none, so
/// nothing is proposed that the check would not.
export function startingChoice(issue: TagHealthIssue, now: Now): BenchChoice {
  const suggested = issue.fix?.value?.trim() ?? null;
  const mode = modeOf(issue, now);
  const own: Record<string, string> = {};
  if (mode === "each") {
    for (const ref of issue.files) {
      const file = now.get(ref);
      if (!file) continue;
      own[ref] = issue.kind === "missing_title" ? titleFromName(file) : (numberNow(issue.kind, file)?.toString() ?? "");
    }
  }
  return {
    pick: mode === "pick" && optionsOf(issue).some((option) => option.value === suggested) ? suggested : null,
    other: false,
    typed: mode === "type" ? (suggested ?? "") : "",
    own,
    cover: issue.fix ? "folder" : "file",
    picked: null,
  };
}

function numberNow(kind: TagHealthKind, file: IndexedTags): number | null {
  return kind === "inconsistent_track_total" ? file.track_total : file.track_number;
}

/// A title for a file that has none, from its name: without the extension, the number in
/// front and the artist before a dash. A number goes only when a mark follows it or it is the
/// file's own track number, so "99 Luftballons" keeps its own.
export function titleFromName(file: Pick<IndexedTags, "file_name" | "artists" | "track_number">): string {
  const stem = file.file_name.replace(/\.[^.\s]{1,5}$/, "");
  let title = stem.trim();
  const numbered = /^(?:\d{1,2}[-.])?(\d{1,3})(\s*[-._)\]]+\s*|\s+)(?=\S)/.exec(title);
  if (numbered && (/[-._)\]]/.test(numbered[2]) || Number(numbered[1]) === file.track_number)) {
    title = title.slice(numbered[0].length);
  }
  if (!title.includes(" ")) title = title.replace(/_/g, " ").trim();
  const artist = file.artists[0];
  if (artist && title.toLowerCase().startsWith(`${artist.toLowerCase()} - `)) {
    title = title.slice(artist.length + 3).trim() || title;
  }
  return title.trim() || stem;
}

/// The value every file gets, or `null` while there is none (or it is not one the field takes).
export function targetOf(issue: TagHealthIssue, mode: BenchMode, choice: BenchChoice): string | null {
  if (mode === "pick" && !choice.other) return choice.pick;
  if (mode !== "type" && mode !== "pick") return null;
  const text = choice.typed.trim();
  const field = fieldOf(issue.kind);
  if (text === "" || field === null) return null;
  if (field === "year") return validDate(text) ? text : null;
  if (NUMBERS.has(field)) {
    const number = parseNumber(text);
    return typeof number === "number" ? String(number) : null;
  }
  if (field === "genres" || field === "artists") return listOf(text).length > 0 ? listOf(text).join("; ") : null;
  return text;
}

/// A list as the editor writes one: names between semicolons.
function listOf(text: string): string[] {
  return text
    .split(";")
    .map((name) => name.trim())
    .filter((name) => name !== "");
}

/// One line of an open row.
export interface BenchRow {
  /// A file's ref, or an album's issue key.
  key: string;
  art: ArtRef | null;
  title: string;
  sub: string;
  /// What it says now; `null` for nothing.
  old: string | null;
  /// What it will say; `null` while that is still to choose.
  next: string | null;
  /// Why this one cannot be changed here: its identity is its tags, or it names several
  /// artists, so its list has to be looked at in the editor.
  locked: "meta" | "several" | null;
  /// The row's new cover (`cover`): a ref, or the chosen image's preview.
  picture?: { art: ArtRef } | { preview: string | null };
  edits: TagEdit[];
}

function fileRow(ref: TrackRef, now: Now): Pick<BenchRow, "key" | "art" | "title" | "sub"> {
  const file = now.get(ref);
  if (!file) return { key: ref, art: null, title: t("tagHealth.file.unknown"), sub: "" };
  return {
    key: ref,
    art: file.art,
    title: nameOf(file),
    sub: [file.artists.join(", "), file.album ?? ""].filter((part) => part !== "").join(" · "),
  };
}

/// The rows of an open issue: the files that change (or could), in the issue's order. Files
/// that already say what was chosen are left out.
export function rowsOf(issue: TagHealthIssue, now: Now, choice: BenchChoice): BenchRow[] {
  const mode = modeOf(issue, now);
  const locked = (ref: TrackRef) => (now.get(ref)?.editable === false ? ("meta" as const) : null);
  switch (mode) {
    case "pick":
    case "type":
      return valueRows(issue, now, choice, mode);
    case "each":
      return issue.files.map((ref) => {
        const file = now.get(ref);
        const old = file && issue.kind !== "missing_title" ? (numberNow(issue.kind, file)?.toString() ?? null) : null;
        const next = choice.own[ref] ?? "";
        const change = ownChange(issue.kind, next, old);
        const row = fileRow(ref, now);
        return {
          ...row,
          // Without a title the name is all there is to know it by.
          title: issue.kind === "missing_title" ? (file?.file_name ?? row.title) : row.title,
          old,
          next,
          locked: locked(ref),
          edits: change && !locked(ref) ? [{ ref, change }] : [],
        };
      });
    case "set": {
      const field = fieldOf(issue.kind);
      return (issue.fix?.edits ?? []).map((edit) => {
        const value = field ? edit.change[field] : undefined;
        const file = now.get(edit.ref);
        return {
          ...fileRow(edit.ref, now),
          old: field && file ? oldValue(field, file) : null,
          next: field && value ? valueText(field, value) : null,
          locked: null,
          edits: [edit],
        };
      });
    }
    case "cover":
      return coverRows(issue, now, choice, locked);
    case "locked":
      return issue.files.map((ref) => ({ ...fileRow(ref, now), old: null, next: null, locked: "meta", edits: [] }));
    default:
      return [];
  }
}

function valueRows(issue: TagHealthIssue, now: Now, choice: BenchChoice, mode: BenchMode): BenchRow[] {
  const target = targetOf(issue, mode, choice);
  const suggested = new Map((issue.fix?.value?.trim() === target ? (issue.fix?.edits ?? []) : []).map((edit) => [edit.ref, edit]));
  /// A file's values, as found; a file that credits both spellings has two.
  const found = new Map<TrackRef, (string | null)[]>();
  for (const { value, files } of issue.values) {
    for (const ref of files) found.set(ref, [...(found.get(ref) ?? []), value]);
  }
  const spellings = new Set(issue.values.flatMap(({ value }) => (value === null ? [] : [value, value.trim()])));
  const rows: BenchRow[] = [];
  for (const ref of issue.files) {
    const values = found.get(ref) ?? [null];
    const old = target === null ? values[0] : values.find((value) => value !== target);
    if (old === undefined) continue;
    const file = now.get(ref);
    const several =
      issue.kind === "near_duplicate_artist" && (file?.artists.length ?? 0) > 1 && !suggested.has(ref) ? "several" : null;
    const locked = file?.editable === false ? "meta" : several;
    const change = target === null || locked ? null : (suggested.get(ref)?.change ?? changeTo(issue.kind, target, file, spellings));
    rows.push({ ...fileRow(ref, now), old, next: target, locked, edits: change ? [{ ref, change }] : [] });
  }
  return rows;
}

/// The change that writes `target` to one file, as the check's own fixes make it.
function changeTo(
  kind: TagHealthKind,
  target: string,
  file: IndexedTags | undefined,
  spellings: ReadonlySet<string>,
): TagChange | null {
  switch (kind) {
    case "near_duplicate_genre": {
      if (!file) return null;
      const genres = file.genres.map((genre) => (spellings.has(genre) ? target : genre));
      return { genres: { set: [...new Set(genres)] } };
    }
    case "near_duplicate_artist": {
      const change: TagChange = { artists: { set: [target] } };
      // The same name as the album artist is the same problem.
      const albumArtist = file?.album_artist;
      if (albumArtist && albumArtist !== target && spellings.has(albumArtist)) change.albumArtist = { set: target };
      return change;
    }
    default: {
      const field = fieldOf(kind);
      if (field === "genres" || field === "artists") return { [field]: { set: listOf(target) } };
      if (field && NUMBERS.has(field)) return { [field]: { set: Number(target) } };
      return field ? { [field]: { set: target } } : null;
    }
  }
}

/// `each`: a file's own change; `null` when there is nothing to write.
function ownChange(kind: TagHealthKind, text: string, old: string | null): TagChange | null {
  const field = fieldOf(kind);
  const value = text.trim();
  if (value === "" || value === old || field === null) return null;
  if (!NUMBERS.has(field)) return { [field]: { set: value } };
  const number = parseNumber(value);
  return typeof number === "number" ? { [field]: { set: number } } : null;
}

function coverRows(
  issue: TagHealthIssue,
  now: Now,
  choice: BenchChoice,
  locked: (ref: TrackRef) => "meta" | null,
): BenchRow[] {
  if (choice.cover === "folder") {
    // Only the files that have an image in their folder, by the check's own edits.
    return (issue.fix?.edits ?? []).map((edit) => {
      const art = now.get(edit.ref)?.art;
      const row = fileRow(edit.ref, now);
      const next = t("tagHealth.cover.folder");
      return { ...row, art: null, old: null, next, locked: null, ...(art ? { picture: { art } } : {}), edits: [edit] };
    });
  }
  const { picked } = choice;
  return issue.files.map((ref) => ({
    ...fileRow(ref, now),
    art: null,
    old: null,
    next: picked ? t("tagEditor.cover.label") : null,
    locked: locked(ref),
    ...(picked ? { picture: { preview: picked.preview } } : {}),
    edits: picked && !locked(ref) ? [{ ref, change: { frontCover: { set: { source: "file", token: picked.token } } } }] : [],
  }));
}

/// The rows of the likely compilations: an album each.
export function albumRows(hints: readonly TagHealthIssue[]): BenchRow[] {
  return hints.map((issue) => ({
    key: issueKey(issue),
    art: issue.art[0] ?? null,
    title: issueTitle(issue),
    sub: [issue.artist ?? "", t("tagHealth.fileCount", { count: issue.files.length })].filter((part) => part !== "").join(" · "),
    old: t("table.column.album"),
    next: t("tagEditor.field.compilation"),
    locked: null,
    edits: issue.fix?.edits ?? [],
  }));
}

/// How many of the issue's files already say what was chosen.
export function alreadyRight(issue: TagHealthIssue, rows: readonly BenchRow[]): number {
  return Math.max(0, issue.files.length - rows.length);
}

/// The rows a choice starts without: those the check's own fix leaves out on purpose (a file
/// by somebody else in a folder of several albums).
export function startingOff(issue: TagHealthIssue, rows: readonly BenchRow[]): string[] {
  if (!issue.fix || issue.fix.edits.length === 0) return [];
  const kept = new Set<string>(issue.fix.edits.map((edit) => edit.ref));
  return rows.filter((row) => !kept.has(row.key) && !row.locked).map((row) => row.key);
}

/// What *Change N files* writes.
export function editsOf(rows: readonly BenchRow[], off: ReadonlySet<string>): TagEdit[] {
  return rows.filter((row) => !off.has(row.key)).flatMap((row) => row.edits);
}
