import { describe, expect, it } from "vitest";
import type { TagHealthKind } from "./api";
import { t } from "./i18n.svelte";
import { FIXES, edit, fix, issue } from "./tagHealthFixtures";
import {
  KIND_ORDER,
  KIND_TEXT,
  SECTION_TEXT,
  groupBySection,
  issueKey,
  issueTitle,
  canOpenEditor,
  editorTarget,
  prefillFor,
  rowChange,
  rowFiles,
} from "./tagHealthIssues";

describe("the change a closed row shows", () => {
  const values = (...list: (string | null)[]) => list.map((value) => ({ value, count: 1, files: [] }));

  it("is the old value and the one the check would write", () => {
    const year = issue("inconsistent_year", "A", { values: values("1969", "1970", null), fix: FIXES.year() });
    expect(rowChange(year)).toEqual({ from: ["1970"], more: 1, to: "1969" });
    expect(rowFiles(year)).toBe(2);
    // No values to show: the field is empty, and the check knows what goes there.
    expect(rowChange(issue("missing_album_artist", "A", { fix: FIXES.albumArtist() }))).toEqual({ from: [null], more: 0, to: "The Beatles" });
  });

  it("is open where there is no clear answer", () => {
    expect(rowChange(issue("inconsistent_year", "A", { values: values("1969", "1970", "1971") }))).toEqual({ from: ["1969", "1970"], more: 1, to: null });
    expect(rowChange(issue("missing_year", "A"))).toEqual({ from: [null], more: 0, to: null });
    expect(rowChange(issue("duplicate_track_number", "A"))).toEqual({ from: [], more: 0, to: null });
    expect(rowFiles(issue("missing_year", "A"))).toBe(2);
  });

  it("names the numbers' order and the folder's image, which have no one value", () => {
    const order = t("tagHealth.fixTo.numberInOrder");
    expect(rowChange(issue("missing_track_number", "A", { fix: FIXES.numbering() }))).toEqual({ from: [null], more: 0, to: order });
    expect(rowChange(issue("duplicate_track_number", "A", { fix: FIXES.numbering() }))).toEqual({ from: [], more: 0, to: order });
    expect(rowChange(issue("missing_cover", "A", { fix: FIXES.folderImage() }))).toEqual({ from: [null], more: 0, to: t("tagHealth.cover.folder") });
  });

  it("only sets values side by side where nothing has to change, and is nothing for locked files", () => {
    const several = issue("several_genres", "", { values: values("Pop, Rock", "Hard Rock/AOR", "Pop/Rock") });
    expect(rowChange(several)).toEqual({ from: ["Pop, Rock", "Hard Rock/AOR"], more: 1 });
    const discs = issue("inconsistent_track_total", "A", { values: values("10", "12"), fix: fix("most_common_value", [edit("a", { trackTotal: { set: 10 } })]) });
    expect(rowChange(discs)).toEqual({ from: ["10", "12"], more: 0 });
    expect(rowChange(issue("not_reliable", "A"))).toBeNull();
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
    for (const name of Object.values(SECTION_TEXT)) expect(t(name)).not.toBe(name);
  });

  it("names the one row with no label by its kind", () => {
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
