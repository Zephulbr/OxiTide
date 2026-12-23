import type { IndexedTags, TagEdit, TagHealth, TagHealthFix, TagHealthIssue, TagHealthKind } from "./api";
import type { TrackRef } from "./refs";

/// Fixtures of the tag health report for tests, with the fix shapes T39 pins in
/// `sources/tag_health.rs` (`every_change_a_fix_can_make_is_one_the_tag_job_accepts`): the
/// camelCase `TagChange`, a `{set}` or `{clear}` per field, `{source: "folder"}` for a cover.

export const edit = (id: string, change: TagEdit["change"]): TagEdit => ({ ref: `local:${id}`, change });

export function fix(kind: TagHealthFix["kind"], edits: TagEdit[], over: Partial<TagHealthFix> = {}): TagHealthFix {
  return { kind, value: null, edits, skipped_meta: 0, ...over };
}

export function issue(
  kind: TagHealthKind,
  label: string,
  over: Partial<TagHealthIssue> = {},
): TagHealthIssue {
  return {
    kind,
    subject: `local:album-${label}`,
    album: null,
    label,
    artist: null,
    art: [],
    files: [`local:${label}-1`, `local:${label}-2`],
    values: [],
    fix: null,
    ...over,
  };
}

/// What the index says of one file (`local_tags_indexed`); by default a clean track of one album.
export function indexed(ref: TrackRef, over: Partial<IndexedTags> = {}): IndexedTags {
  const id = ref.slice(6);
  return {
    ref,
    editable: true,
    file_name: `${id}.flac`,
    title: `Title of ${id}`,
    artists: ["The Beatles"],
    album: "Abbey Road",
    album_ref: "local:abbey",
    album_artist: "The Beatles",
    track_number: 7,
    track_total: 17,
    disc_number: 1,
    disc_total: 1,
    year: 2019,
    genres: ["Rock"],
    compilation: false,
    art: "local:art-abbey",
    cover: "embedded",
    ...over,
  };
}

/// One fix of each kind a one-click fix can have, with its real change.
export const FIXES = {
  year: () =>
    fix("most_common_value", [edit("a", { year: { set: "1969" } }), edit("b", { year: { set: "1969" } })], {
      value: "1969",
    }),
  genres: () =>
    fix("most_common_value", [edit("a", { genres: { set: ["Rock", "Pop"] } }), edit("b", { genres: { set: ["Rock", "Pop"] } })]),
  albumArtist: () =>
    fix("set_album_artist", [edit("a", { albumArtist: { set: "The Beatles" } }), edit("b", { albumArtist: { set: "The Beatles" } })], {
      value: "The Beatles",
    }),
  spelling: () =>
    fix("most_common_spelling", [edit("a", { album: { set: "Abbey Road" } }), edit("b", { album: { set: "Abbey Road" } })], {
      value: "Abbey Road",
    }),
  artistSpelling: () =>
    fix("most_common_spelling", [edit("a", { artists: { set: ["Blue Öyster Cult"] }, albumArtist: { set: "Blue Öyster Cult" } })], {
      value: "Blue Öyster Cult",
    }),
  genreSpelling: () =>
    fix("most_common_spelling", [edit("a", { genres: { set: ["Punk Rock"] } }), edit("b", { genres: { set: ["Rock", "Punk Rock"] } })], {
      value: "Punk Rock",
    }),
  numbering: () =>
    fix("number_in_order", [
      edit("a", { trackNumber: { set: 1 } }),
      edit("b", { trackNumber: { set: 2 } }),
      edit("c", { trackNumber: { set: 3 } }),
    ]),
  compilation: (...ids: string[]) =>
    fix("mark_compilation", ids.map((id) => edit(id, { compilation: { set: true } }))),
  folderImage: () =>
    fix("use_folder_image", [edit("a", { frontCover: { set: { source: "folder" } } }), edit("b", { frontCover: { set: { source: "folder" } } })]),
};

export function report(over: Partial<TagHealth> = {}): TagHealth {
  const issues = over.issues ?? [];
  return {
    issues,
    hints: [],
    ignored: [],
    count: issues.length,
    tracks: 120,
    computed_at: 1_700_000_000_000,
    ...over,
  };
}
