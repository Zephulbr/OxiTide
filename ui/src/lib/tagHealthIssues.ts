import type { TagChange, TagEdit, TagHealthIssue, TagHealthKind } from "./api";
import { i18n, t, type MessageKey } from "./i18n.svelte";
import type { TrackRef } from "./refs";

/// Tag health (V2-D40): the pure rules of the page. `subject`, `label` and `values` of an
/// issue are tag values (a user's own spelling of a title or a name): they are shown as text
/// and never become a message key, an id or a log line.

/// The kinds in the order the page lists them, and the words of each. The record is
/// exhaustive on purpose: a new kind in `api.ts` fails the type check here.
export const KIND_TEXT: Record<TagHealthKind, { name: MessageKey; help: MessageKey }> = {
  missing_title: { name: "tagHealth.kind.missingTitle", help: "tagHealth.help.missingTitle" },
  missing_artist: { name: "tagHealth.kind.missingArtist", help: "tagHealth.help.missingArtist" },
  missing_album: { name: "tagHealth.kind.missingAlbum", help: "tagHealth.help.missingAlbum" },
  missing_year: { name: "tagHealth.kind.missingYear", help: "tagHealth.help.missingYear" },
  missing_cover: { name: "tagHealth.kind.missingCover", help: "tagHealth.help.missingCover" },
  missing_track_number: { name: "tagHealth.kind.missingTrackNumber", help: "tagHealth.help.missingTrackNumber" },
  duplicate_track_number: {
    name: "tagHealth.kind.duplicateTrackNumber",
    help: "tagHealth.help.duplicateTrackNumber",
  },
  missing_album_artist: { name: "tagHealth.kind.missingAlbumArtist", help: "tagHealth.help.missingAlbumArtist" },
  inconsistent_album_artist: {
    name: "tagHealth.kind.inconsistentAlbumArtist",
    help: "tagHealth.help.inconsistentAlbumArtist",
  },
  inconsistent_year: { name: "tagHealth.kind.inconsistentYear", help: "tagHealth.help.inconsistentYear" },
  inconsistent_genre: { name: "tagHealth.kind.inconsistentGenre", help: "tagHealth.help.inconsistentGenre" },
  inconsistent_disc_total: {
    name: "tagHealth.kind.inconsistentDiscTotal",
    help: "tagHealth.help.inconsistentDiscTotal",
  },
  inconsistent_track_total: {
    name: "tagHealth.kind.inconsistentTrackTotal",
    help: "tagHealth.help.inconsistentTrackTotal",
  },
  near_duplicate_album_title: {
    name: "tagHealth.kind.nearDuplicateAlbumTitle",
    help: "tagHealth.help.nearDuplicateAlbumTitle",
  },
  near_duplicate_album_artist: {
    name: "tagHealth.kind.nearDuplicateAlbumArtist",
    help: "tagHealth.help.nearDuplicateAlbumArtist",
  },
  near_duplicate_artist: { name: "tagHealth.kind.nearDuplicateArtist", help: "tagHealth.help.nearDuplicateArtist" },
  near_duplicate_genre: { name: "tagHealth.kind.nearDuplicateGenre", help: "tagHealth.help.nearDuplicateGenre" },
  not_reliable: { name: "tagHealth.kind.notReliable", help: "tagHealth.help.notReliable" },
};

/// The kinds, in the order the backend sorts them (the order of the table above).
export const KIND_ORDER = Object.keys(KIND_TEXT) as TagHealthKind[];

/// An issue's identity: what the ignore commands take is `(subject, kind)`. Only a key, for
/// keeping a row's state across a refresh; never shown.
export function issueKey(issue: Pick<TagHealthIssue, "kind" | "subject">): string {
  return `${issue.kind}\u001f${issue.subject}`;
}

export interface IssueGroup {
  kind: TagHealthKind;
  issues: TagHealthIssue[];
}

/// The issues grouped by kind, kinds in the page's order, each group in the order given
/// (the backend sorts by kind then label). One pass.
export function groupByKind(issues: readonly TagHealthIssue[]): IssueGroup[] {
  const groups = new Map<TagHealthKind, TagHealthIssue[]>();
  for (const issue of issues) {
    const list = groups.get(issue.kind);
    if (list) list.push(issue);
    else groups.set(issue.kind, [issue]);
  }
  return KIND_ORDER.filter((kind) => groups.has(kind)).map((kind) => ({
    kind,
    issues: groups.get(kind) as TagHealthIssue[],
  }));
}

function sameChange(a: TagChange, b: TagChange): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

/// The change *Edit tags…* hands the editor: the fix's change when every file gets the same one.
/// A fix that gives each file its own value (*number in order*) has no single change, and an
/// issue with no fix has none to propose: the editor then opens on the files as they are.
export function prefillFor(issue: TagHealthIssue): TagChange | undefined {
  const edits = issue.fix?.edits;
  if (!edits || edits.length === 0) return undefined;
  const first = edits[0].change;
  return edits.every((edit) => sameChange(edit.change, first)) ? first : undefined;
}

/// What *Edit tags…* opens the editor on. With a prefilled change, only the files the fix names:
/// the fix leaves out the files it cannot apply to (no folder image for *Use folder image*,
/// a `meta:` key, a file that already has the value), and the editor would otherwise write the
/// change to them too, or fail on them. Without one, every file of the issue, as they are.
export function editorTarget(issue: TagHealthIssue): { refs: TrackRef[]; prefill: TagChange | undefined } {
  const prefill = prefillFor(issue);
  if (prefill && issue.fix) return { refs: issue.fix.edits.map((edit) => edit.ref), prefill };
  return { refs: [...issue.files], prefill: undefined };
}

/// Whether *Edit tags…* is offered: not for files that cannot be identified reliably, which the
/// editor refuses to write (V2-D32).
export function canOpenEditor(issue: Pick<TagHealthIssue, "kind">): boolean {
  return issue.kind !== "not_reliable";
}

/// One field a change sets, as the dialog shows it.
export interface ChangeLine {
  /// Which field it is: a stable key for the view's lists.
  field: keyof TagChange;
  /// The field's name, as a message.
  label: string;
  /// The new value, a tag value (or a word for a cleared field or a cover).
  value: string;
}

const FIELD_LABEL: Record<keyof TagChange, MessageKey> = {
  title: "table.column.title",
  artists: "info.artists",
  album: "table.column.album",
  albumArtist: "tagEditor.field.albumArtist",
  trackNumber: "tagEditor.field.trackNumber",
  trackTotal: "tagHealth.field.trackTotal",
  discNumber: "tagEditor.field.discNumber",
  discTotal: "tagHealth.field.discTotal",
  year: "tagEditor.field.year",
  genres: "tagEditor.field.genres",
  composer: "tagEditor.field.composer",
  compilation: "tagEditor.field.compilation",
  comment: "tagEditor.field.comment",
  frontCover: "tagEditor.cover.label",
};

const FIELD_ORDER = Object.keys(FIELD_LABEL) as (keyof TagChange)[];

/// `Intl.ListFormat` is ES2021; the project's TypeScript lib stops at ES2020, so it is typed here.
type ListFormatter = new (locale: string, options: { style: string; type: string }) => { format(list: string[]): string };

/// A list of names (genres, artists) as the language reads a list: "Rock and Pop". Where the
/// webview has no `Intl.ListFormat` the names are comma-separated.
function joinNames(names: string[]): string {
  const ListFormat = (Intl as unknown as { ListFormat?: ListFormatter }).ListFormat;
  return ListFormat ? new ListFormat(i18n.locale, { style: "long", type: "conjunction" }).format(names) : names.join(", ");
}

function valueText(key: keyof TagChange, field: NonNullable<TagChange[keyof TagChange]>): string {
  if (field.clear) return t("tagHealth.fix.cleared");
  const value = field.set;
  if (key === "frontCover") return t("tagEditor.cover.folderPending");
  if (Array.isArray(value)) return joinNames(value);
  if (typeof value === "boolean") return value ? t("tagHealth.value.yes") : t("tagHealth.value.no");
  return String(value);
}

/// What a change does, field by field, from the change itself (never from the fix's kind or
/// its `value`), so the dialog cannot disagree with what the job writes.
export function describeChange(change: TagChange): ChangeLine[] {
  const lines: ChangeLine[] = [];
  for (const key of FIELD_ORDER) {
    const field = change[key];
    if (!field) continue;
    lines.push({ field: key, label: t(FIELD_LABEL[key]), value: valueText(key, field) });
  }
  return lines;
}

/// A fix's change as one block when every file gets the same, else `null` (each file then
/// shows its own).
export function sharedChange(edits: readonly TagEdit[]): ChangeLine[] | null {
  if (edits.length === 0) return [];
  const first = edits[0].change;
  return edits.every((edit) => sameChange(edit.change, first)) ? describeChange(first) : null;
}

/// The one-click fix's button for a field it sets to one value for every file.
const SET_FIELD: Partial<Record<keyof TagChange, MessageKey>> = {
  albumArtist: "tagHealth.fixTo.albumArtist",
  year: "tagHealth.fixTo.year",
  genres: "tagHealth.fixTo.genre",
  discTotal: "tagHealth.fixTo.discTotal",
  trackTotal: "tagHealth.fixTo.trackTotal",
};

/// The one-click fix's button says the change it makes ("Set year to 1969"), or `null` when
/// the issue has none. The value comes from the change itself, as in the dialog, so the two
/// cannot disagree; a change no wording covers falls back to *Fix now*. A spelling is the fix's
/// own value: it can go to two fields (an artist and the album artist) or sit among each
/// file's other genres, so no one line of the change is it.
export function fixLabel(issue: Pick<TagHealthIssue, "fix">): string | null {
  const fix = issue.fix;
  if (!fix) return null;
  if (fix.kind === "number_in_order") return t("tagHealth.fixTo.numberInOrder");
  if (fix.kind === "use_folder_image") return t("tagHealth.fixTo.folderImage");
  if (fix.kind === "most_common_spelling" && fix.value !== null) {
    return t("tagHealth.fixTo.spelling", { value: fix.value });
  }
  const lines = sharedChange(fix.edits);
  if (lines?.length === 1) {
    const [line] = lines;
    const key = SET_FIELD[line.field];
    if (key) return t(key, { value: line.value });
  }
  return t("tagHealth.action.fixNow");
}
