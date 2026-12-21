import type { TagEdit, TagHealth, TagHealthFix, TagHealthIssue, TagHealthKind } from "./api";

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
    files: [`local:${label}-1`, `local:${label}-2`],
    values: [],
    fix: null,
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
  folderImage: () =>
    fix("use_folder_image", [edit("a", { frontCover: { set: { source: "folder" } } }), edit("b", { frontCover: { set: { source: "folder" } } })]),
};

export function report(over: Partial<TagHealth> = {}): TagHealth {
  const issues = over.issues ?? [];
  return {
    issues,
    ignored: [],
    count: issues.length,
    tracks: 120,
    computed_at: 1_700_000_000_000,
    ...over,
  };
}
