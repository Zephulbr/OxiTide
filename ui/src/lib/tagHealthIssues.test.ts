import { describe, expect, it } from "vitest";
import type { TagHealthKind } from "./api";
import { t } from "./i18n.svelte";
import { FIXES, edit, fix, issue } from "./tagHealthFixtures";
import {
  KIND_ORDER,
  KIND_TEXT,
  SECTION_TEXT,
  describeChange,
  evidenceText,
  groupBySection,
  issueKey,
  issueTitle,
  canOpenEditor,
  editorTarget,
  fixLabel,
  prefillFor,
  sharedChange,
} from "./tagHealthIssues";

describe("fixLabel", () => {
  it("says the change each one-click fix makes, its value read from the change", () => {
    const label = (f: ReturnType<(typeof FIXES)[keyof typeof FIXES]>) => fixLabel({ fix: f });
    expect(label(FIXES.year())).toBe(t("tagHealth.fixTo.year", { value: "1969" }));
    expect(label(FIXES.albumArtist())).toBe(t("tagHealth.fixTo.albumArtist", { value: "The Beatles" }));
    expect(label(FIXES.spelling())).toBe(t("tagHealth.fixTo.spelling", { value: "Abbey Road" }));
    // One spelling, to two fields or among each file's other genres.
    expect(label(FIXES.artistSpelling())).toBe(t("tagHealth.fixTo.spelling", { value: "Blue Öyster Cult" }));
    expect(label(FIXES.genreSpelling())).toBe(t("tagHealth.fixTo.spelling", { value: "Punk Rock" }));
    expect(label(FIXES.numbering())).toBe(t("tagHealth.fixTo.numberInOrder"));
    expect(label(FIXES.folderImage())).toBe(t("tagHealth.fixTo.folderImage"));
    // A list of genres reads as one value ("Rock and Pop"), never a key or a raw array.
    expect(label(FIXES.genres())).toMatch(/Rock.*Pop/);
    expect(label(FIXES.genres())).not.toBe(t("tagHealth.action.fixNow"));
  });

  it("is null without a fix, and Fix now for a change no wording covers", () => {
    expect(fixLabel({ fix: null })).toBeNull();
    // Two fields at once, or a field with no wording of its own.
    const two = fix("most_common_value", [edit("a", { year: { set: "1969" }, genres: { set: ["Rock"] } })]);
    expect(fixLabel({ fix: two })).toBe(t("tagHealth.action.fixNow"));
    const comment = fix("most_common_value", [edit("a", { comment: { clear: true } })]);
    expect(fixLabel({ fix: comment })).toBe(t("tagHealth.action.fixNow"));
  });
});

describe("the kinds", () => {
  it("has the twenty kinds, each with a name and an explanation that are real messages", () => {
    expect(KIND_ORDER).toHaveLength(20);
    for (const kind of KIND_ORDER) {
      const { name, help } = KIND_TEXT[kind];
      // A message that is missing reads back as its key.
      expect(t(name)).not.toBe(name);
      expect(t(help)).not.toBe(help);
    }
  });

  it("puts each issue in a section by what it does to the library, in the page's order", () => {
    const issues = [
      issue("missing_title", "B"),
      issue("missing_title", "A"),
      issue("inconsistent_album_artist", "Split"),
      issue("inconsistent_year", "Y"),
      issue("near_duplicate_genre", "Punk"),
      issue("near_duplicate_artist", "Beatles"),
      issue("not_reliable", "Z"),
    ];
    const sections = groupBySection(issues);
    expect(sections.map((section) => section.id)).toEqual(["splits", "differs", "missing", "locked"]);
    // Artists lead the splits; the rest keep the order given.
    expect(sections[0].issues.map((entry) => entry.label)).toEqual(["Beatles", "Split", "Punk"]);
    expect(sections[2].issues.map((entry) => entry.label)).toEqual(["B", "A"]);
    expect(groupBySection([])).toEqual([]);
    for (const { name, help } of Object.values(SECTION_TEXT)) {
      expect(t(name)).not.toBe(name);
      expect(t(help)).not.toBe(help);
    }
  });

  it("says what is missing on a row with no values, and names the one row with no label", () => {
    expect(evidenceText(issue("missing_year", "A"))).toBe(t("tagHealth.found.noYear", { count: 2 }));
    expect(evidenceText(issue("not_reliable", "A"))).toBe(t("tagHealth.fileCount", { count: 2 }));
    expect(issueTitle(issue("missing_year", "Abbey Road"))).toBe("Abbey Road");
    expect(issueTitle(issue("several_genres", ""))).toBe(t("tagHealth.kind.severalGenres"));
  });

  it("keys an issue by kind and subject, so a refresh keeps a row's state", () => {
    const a = issue("missing_title", "A");
    expect(issueKey(a)).toBe(issueKey({ ...a }));
    expect(issueKey(a)).not.toBe(issueKey({ ...a, subject: "local:other" }));
    expect(issueKey(a)).not.toBe(issueKey({ ...a, kind: "missing_artist" as TagHealthKind }));
  });
});

describe("what Fix… hands the editor", () => {
  it("is the fix's change when every file gets the same one", () => {
    expect(prefillFor(issue("inconsistent_year", "A", { fix: FIXES.year() }))).toEqual({ year: { set: "1969" } });
    expect(prefillFor(issue("inconsistent_genre", "A", { fix: FIXES.genres() }))).toEqual({
      genres: { set: ["Rock", "Pop"] },
    });
    expect(prefillFor(issue("missing_album_artist", "A", { fix: FIXES.albumArtist() }))).toEqual({
      albumArtist: { set: "The Beatles" },
    });
    expect(prefillFor(issue("near_duplicate_album_title", "A", { fix: FIXES.spelling() }))).toEqual({
      album: { set: "Abbey Road" },
    });
    expect(prefillFor(issue("missing_cover", "A", { fix: FIXES.folderImage() }))).toEqual({
      frontCover: { set: { source: "folder" } },
    });
  });

  it("is nothing when the files get different numbers, or when there is no fix", () => {
    expect(prefillFor(issue("duplicate_track_number", "A", { fix: FIXES.numbering() }))).toBeUndefined();
    expect(prefillFor(issue("near_duplicate_genre", "A", { fix: FIXES.genreSpelling() }))).toBeUndefined();
    expect(prefillFor(issue("missing_title", "A"))).toBeUndefined();
    expect(prefillFor(issue("missing_title", "A", { fix: fix("most_common_value", []) }))).toBeUndefined();
  });

  it("opens on the fix's files only when it prefills, so files the fix leaves out are not written", () => {
    // Three files lack a cover; only two have a folder image, and the fix names those two.
    const cover = issue("missing_cover", "A", {
      files: ["local:a", "local:b", "local:c"],
      fix: FIXES.folderImage(),
    });
    const target = editorTarget(cover);
    expect(target.prefill).toEqual({ frontCover: { set: { source: "folder" } } });
    expect(target.refs).toEqual(FIXES.folderImage().edits.map((e) => e.ref));
    expect(target.refs).not.toContain("local:c");
  });

  it("opens on every file of the issue, as they are, without a prefill", () => {
    const numbering = issue("duplicate_track_number", "A", { fix: FIXES.numbering() });
    expect(editorTarget(numbering)).toEqual({ refs: numbering.files, prefill: undefined });
    const title = issue("missing_title", "A");
    expect(editorTarget(title)).toEqual({ refs: title.files, prefill: undefined });
  });

  it("is not offered for files that cannot be identified reliably", () => {
    expect(canOpenEditor(issue("not_reliable", "A"))).toBe(false);
    expect(canOpenEditor(issue("several_genres", ""))).toBe(false);
    expect(canOpenEditor(issue("missing_title", "A"))).toBe(true);
  });
});

describe("describing a change", () => {
  it("names each field and its new value, in the editor's order", () => {
    const lines = describeChange({
      genres: { set: ["Rock", "Pop"] },
      year: { set: "1969" },
      discTotal: { set: 2 },
    });
    expect(lines).toEqual([
      { field: "discTotal", label: t("tagHealth.field.discTotal"), value: "2" },
      { field: "year", label: t("tagEditor.field.year"), value: "1969" },
      // A list of names reads as the locale reads a list.
      { field: "genres", label: t("tagEditor.field.genres"), value: "Rock and Pop" },
    ]);
  });

  it("words a cleared field and a folder cover, never a path or a token", () => {
    expect(describeChange({ comment: { clear: true } })).toEqual([
      { field: "comment", label: t("tagEditor.field.comment"), value: t("tagHealth.fix.cleared") },
    ]);
    expect(describeChange({ frontCover: { set: { source: "folder" } } })).toEqual([
      { field: "frontCover", label: t("tagEditor.cover.label"), value: t("tagEditor.cover.folderPending") },
    ]);
    expect(describeChange({ compilation: { set: true } })[0].value).toBe(t("tagHealth.value.yes"));
  });

  it("shows one block when every file gets the same change, and none to share otherwise", () => {
    expect(sharedChange(FIXES.year().edits)).toEqual([
      { field: "year", label: t("tagEditor.field.year"), value: "1969" },
    ]);
    expect(sharedChange(FIXES.numbering().edits)).toBeNull();
    expect(sharedChange([])).toEqual([]);
    expect(sharedChange([edit("a", { year: { set: "1" } }), edit("b", { year: { set: "2" } })])).toBeNull();
  });
});
