import type { TagChange, TagHealthIssue, TagHealthKind } from "./api";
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
  several_genres: { name: "tagHealth.kind.severalGenres", help: "tagHealth.help.severalGenres" },
  not_reliable: { name: "tagHealth.kind.notReliable", help: "tagHealth.help.notReliable" },
  maybe_compilation: { name: "tagHealth.kind.maybeCompilation", help: "tagHealth.help.maybeCompilation" },
};

/// The kinds, in the order the backend sorts them (the order of the table above).
export const KIND_ORDER = Object.keys(KIND_TEXT) as TagHealthKind[];

/// An issue's identity: what the ignore commands take is `(subject, kind)`. Only a key, for
/// keeping a row's state across a refresh; never shown.
export function issueKey(issue: Pick<TagHealthIssue, "kind" | "subject">): string {
  return `${issue.kind}\u001f${issue.subject}`;
}

/// The page's sections, by what an issue does to the library: one thing under two names, files
/// of an album that disagree, something nobody wrote down, files the editor leaves alone.
export type SectionId = "splits" | "differs" | "missing" | "locked";

export const SECTION_TEXT: Record<SectionId, MessageKey> = {
  splits: "tagHealth.section.splits",
  differs: "tagHealth.section.differs",
  missing: "tagHealth.section.missing",
  locked: "tagHealth.kind.notReliable",
};

const SECTION_ORDER = Object.keys(SECTION_TEXT) as SectionId[];

function sectionOf(kind: TagHealthKind): SectionId {
  switch (kind) {
    case "near_duplicate_album_title":
    case "near_duplicate_album_artist":
    case "near_duplicate_artist":
    case "near_duplicate_genre":
    case "inconsistent_album_artist":
      return "splits";
    case "inconsistent_year":
    case "inconsistent_genre":
    case "inconsistent_disc_total":
    case "inconsistent_track_total":
    case "duplicate_track_number":
      return "differs";
    case "not_reliable":
      return "locked";
    default:
      return "missing";
  }
}

export interface IssueSection {
  id: SectionId;
  issues: TagHealthIssue[];
}

/// The issues by section, in the page's order; inside one, by kind and then as given (the
/// backend sorts by kind then label). Artists come first among the splits: they show in most
/// places. One pass.
export function groupBySection(issues: readonly TagHealthIssue[]): IssueSection[] {
  const groups = new Map<SectionId, TagHealthIssue[]>();
  for (const issue of issues) {
    const id = sectionOf(issue.kind);
    const list = groups.get(id);
    if (list) list.push(issue);
    else groups.set(id, [issue]);
  }
  const rank = (issue: TagHealthIssue) =>
    issue.kind === "near_duplicate_artist" ? -2 : issue.kind === "near_duplicate_album_artist" ? -1 : 0;
  groups.get("splits")?.sort((a, b) => rank(a) - rank(b));
  return SECTION_ORDER.filter((id) => groups.has(id)).map((id) => ({ id, issues: groups.get(id) as TagHealthIssue[] }));
}

/// The change a closed row shows.
export interface RowChange {
  /// The old values; `null` is one that is not set.
  from: (string | null)[];
  /// Old values that are not shown.
  more: number;
  /// The new value; `null` while it is the user's to choose, absent when nothing has to change.
  to?: string | null;
}

/// The values of a row with no clear answer, side by side.
const VALUES_SHOWN = 2;

/// An issue's change at a glance: what the check would write over what is there, or that it is
/// the user's to say. `null` for files the editor leaves alone.
export function rowChange(issue: Pick<TagHealthIssue, "kind" | "values" | "fix">): RowChange | null {
  if (issue.kind === "not_reliable") return null;
  const values = [...new Set(issue.values.map((entry) => entry.value?.trim() || null))];
  const several = { from: values.slice(0, VALUES_SHOWN), more: Math.max(0, values.length - VALUES_SHOWN) };
  if (issue.kind === "several_genres") return several;
  const { fix } = issue;
  if (fix?.kind === "number_in_order") {
    const missing = issue.kind === "missing_track_number";
    return { from: missing ? [null] : [], more: 0, to: t("tagHealth.fixTo.numberInOrder") };
  }
  if (fix?.kind === "use_folder_image") return { from: [null], more: 0, to: t("tagHealth.cover.folder") };
  const to = fix?.value?.trim();
  if (to) {
    const others = values.filter((value) => value !== to);
    return { from: [others[0] ?? null], more: Math.max(0, others.length - 1), to };
  }
  // Each disc its own total: the values say what differs, and the open row the rest.
  if (fix) return several;
  if (values.length > 0) return { ...several, to: null };
  return { from: issue.kind === "duplicate_track_number" ? [] : [null], more: 0, to: null };
}

/// How many files a row is about: those that change, when the check knows.
export function rowFiles(issue: Pick<TagHealthIssue, "files" | "fix">): number {
  return issue.fix?.edits.length || issue.files.length;
}

/// The row's title. Only `several_genres` has no label of its own.
export function issueTitle(issue: Pick<TagHealthIssue, "kind" | "label">): string {
  return issue.label || t(KIND_TEXT[issue.kind].name);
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
/// editor refuses to write (V2-D32), nor for the several-genres row, whose files share nothing
/// but having a list.
export function canOpenEditor(issue: Pick<TagHealthIssue, "kind">): boolean {
  return issue.kind !== "not_reliable" && issue.kind !== "several_genres";
}

export const FIELD_LABEL: Record<keyof TagChange, MessageKey> = {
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

export const FIELD_ORDER = Object.keys(FIELD_LABEL) as (keyof TagChange)[];

/// `Intl.ListFormat` is ES2021; the project's TypeScript lib stops at ES2020, so it is typed here.
type ListFormatter = new (locale: string, options: { style: string; type: string }) => { format(list: string[]): string };

/// A list of names (genres, artists) as the language reads a list: "Rock and Pop". Where the
/// webview has no `Intl.ListFormat` the names are comma-separated.
export function joinNames(names: string[]): string {
  const ListFormat = (Intl as unknown as { ListFormat?: ListFormatter }).ListFormat;
  return ListFormat ? new ListFormat(i18n.locale, { style: "long", type: "conjunction" }).format(names) : names.join(", ");
}

export function valueText(key: keyof TagChange, field: NonNullable<TagChange[keyof TagChange]>): string {
  if (field.clear) return t("tagHealth.fix.cleared");
  const value = field.set;
  if (key === "frontCover") return t("tagEditor.cover.folderPending");
  if (Array.isArray(value)) return joinNames(value);
  if (typeof value === "boolean") return value ? t("tagHealth.value.yes") : t("tagHealth.value.no");
  return String(value);
}
