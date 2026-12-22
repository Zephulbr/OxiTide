import type { IndexedTags, TagChange, TagEdit, TagHealthIssue, TagHealthValue } from "./api";
import { nameOf } from "./fileNames.svelte";
import { t } from "./i18n.svelte";
import { FIELD_LABEL, FIELD_ORDER, joinNames, valueText } from "./tagHealthIssues";
import type { TrackRef } from "./refs";

/// What a tag fix does, as its dialog shows it (V2-D40): the old value beside the new one, by
/// album. Pure: the edits come from the report, the old values from the index
/// (`local_tags_indexed`). Every value here is a tag value: text only, never a key or a log line.

export type Now = ReadonlyMap<TrackRef, IndexedTags>;

/// One old value and what it becomes, with the files it is so for. `old` is `null` when it is
/// not known (the index has no such file).
export interface ChangePair {
  old: string | null;
  value: string;
  count: number;
}

export interface FieldChange {
  field: keyof TagChange;
  label: string;
  /// The commonest first.
  pairs: ChangePair[];
}

/// What a file has now in a field; `null` for nothing.
export function oldValue(field: keyof TagChange, file: IndexedTags): string | null {
  const text = (value: string | number | null) => (value === null || value === "" ? null : String(value));
  switch (field) {
    case "title":
      return text(file.title);
    case "artists":
      return text(joinNames(file.artists));
    case "album":
      return text(file.album);
    case "albumArtist":
      return text(file.album_artist);
    case "trackNumber":
      return text(file.track_number);
    case "trackTotal":
      return text(file.track_total);
    case "discNumber":
      return text(file.disc_number);
    case "discTotal":
      return text(file.disc_total);
    case "year":
      return text(file.year);
    case "genres":
      return text(joinNames(file.genres));
    case "compilation":
      return file.compilation ? t("tagHealth.value.yes") : t("tagHealth.value.no");
    default:
      // A cover (a fix only writes one where there is none) and the fields no fix sets.
      return null;
  }
}

/// The changes of `edits`, field by field, files with the same old and new value counted
/// together.
export function changesOf(edits: readonly TagEdit[], now: Now): FieldChange[] {
  const out: FieldChange[] = [];
  for (const field of FIELD_ORDER) {
    const pairs = new Map<string, ChangePair>();
    for (const edit of edits) {
      const change = edit.change[field];
      if (!change) continue;
      const file = now.get(edit.ref);
      const old = file ? (oldValue(field, file) ?? t("tagHealth.value.notSet")) : null;
      const value = valueText(field, change);
      const key = `${old ?? ""}\u001f${value}`;
      const pair = pairs.get(key);
      if (pair) pair.count += 1;
      else pairs.set(key, { old, value, count: 1 });
    }
    if (pairs.size === 0) continue;
    out.push({
      field,
      label: t(FIELD_LABEL[field]),
      pairs: [...pairs.values()].sort((a, b) => b.count - a.count),
    });
  }
  return out;
}

/// How many different values of one field are listed; the rest are a number.
export const PAIRS_MAX = 4;

/// A file's name for a list; the view words an unknown one.
export function fileName(ref: TrackRef, now: Now): string {
  const file = now.get(ref);
  return file ? nameOf(file) : t("tagHealth.file.unknown");
}

/// The edits of several fixes as one job, which takes each file once: a file's changes are
/// joined, and where two fixes set one field the first wins (the check runs again after the
/// job, so the other comes back if it still holds). The fixes' own edits are never changed.
export function mergeEdits(fixes: readonly (readonly TagEdit[])[]): TagEdit[] {
  const merged = new Map<TrackRef, TagEdit>();
  for (const edits of fixes) {
    for (const edit of edits) {
      const before = merged.get(edit.ref);
      merged.set(edit.ref, before ? { ref: edit.ref, change: { ...edit.change, ...before.change } } : edit);
    }
  }
  return [...merged.values()];
}

/// The genres a value of *Several genres* starts with.
export function startingPicks(value: TagHealthValue): string[] {
  return (value.parts ?? []).filter((part) => part.keep).map((part) => part.name);
}

/// The edits that split genre lists: each value's files get the genres picked for it, in the value's
/// order. A value with none picked, or whose files already say just that, is left as it is.
export function tidyEdits(values: readonly TagHealthValue[], picks: readonly (readonly string[])[]): TagEdit[] {
  return values.flatMap((value, index) => {
    const genres = (value.parts ?? []).map((part) => part.name).filter((name) => picks[index]?.includes(name));
    if (genres.length === 0 || genres.join("; ") === value.value) return [];
    return value.files.map((ref): TagEdit => ({ ref, change: { genres: { set: genres } } }));
  });
}

/// The chips that name the albums of a hint row. Two albums of one title say who they are by.
export function albumNames(issues: readonly TagHealthIssue[]): string[] {
  const titles = new Map<string, number>();
  for (const issue of issues) titles.set(issue.label, (titles.get(issue.label) ?? 0) + 1);
  return issues.map((issue) =>
    (titles.get(issue.label) ?? 0) > 1 && issue.artist ? `${issue.label} · ${issue.artist}` : issue.label,
  );
}
