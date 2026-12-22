import { describe, expect, it, vi } from "vitest";
import type { IndexedTags, PickedCover, TagHealthIssue } from "./api";
import { t } from "./i18n.svelte";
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
  takesOther,
  targetOf,
  titleFromName,
  type BenchChoice,
} from "./tagBench";
import { ALBUMS_KEY, createTagBench, type TagBenchDeps } from "./tagBench.svelte";
import { FIXES, edit, fix, indexed, issue } from "./tagHealthFixtures";
import { issueKey } from "./tagHealthIssues";

const now = (...files: IndexedTags[]) => new Map(files.map((file) => [file.ref, file]));
const nothing = new Map<TrackRef, IndexedTags>();
const picking = (over: Partial<BenchChoice> = {}): BenchChoice => ({
  pick: null,
  other: false,
  typed: "",
  own: {},
  cover: "folder",
  picked: null,
  ...over,
});

const punk = () =>
  issue("near_duplicate_genre", "Punk Rock", {
    files: ["local:a", "local:b", "local:c"],
    values: [
      { value: "Punk Rock", count: 2, files: ["local:a", "local:c"] },
      { value: "Punk-Rock", count: 1, files: ["local:b"] },
    ],
    fix: fix("most_common_spelling", [edit("b", { genres: { set: ["Punk Rock", "Live"] } })], { value: "Punk Rock" }),
  });
const punkNow = () =>
  now(
    indexed("local:a", { genres: ["Punk Rock"] }),
    indexed("local:b", { genres: ["Punk-Rock", "Live"] }),
    indexed("local:c", { genres: ["Live", "Punk Rock", "Punk-Rock"] }),
  );

describe("a name spelled two ways", () => {
  it("opens on the check's own answer, with the files that change and its own edits", () => {
    const entry = punk();
    const choice = startingChoice(entry, punkNow());
    expect(choice.pick).toBe("Punk Rock");
    expect(optionsOf(entry)).toEqual([
      { value: "Punk Rock", count: 2 },
      { value: "Punk-Rock", count: 1 },
    ]);
    expect(takesOther(entry)).toBe(false);
    const rows = rowsOf(entry, punkNow(), choice);
    expect(rows.map((row) => [row.key, row.old, row.next])).toEqual([["local:b", "Punk-Rock", "Punk Rock"]]);
    expect(rows[0].sub).toBe("The Beatles · Abbey Road");
    expect(rows[0].edits[0].change).toBe(entry.fix?.edits[0].change);
    expect(alreadyRight(entry, rows)).toBe(2);
  });

  it("turns around with the other spelling, and keeps each file's other genres", () => {
    const rows = rowsOf(punk(), punkNow(), picking({ pick: "Punk-Rock" }));
    expect(rows.map((row) => row.key)).toEqual(["local:a", "local:c"]);
    expect(editsOf(rows, new Set())).toEqual([
      edit("a", { genres: { set: ["Punk-Rock"] } }),
      // Both spellings in one file become one genre.
      edit("c", { genres: { set: ["Live", "Punk-Rock"] } }),
    ]);
    expect(editsOf(rows, new Set(["local:a"])).map((entry) => entry.ref)).toEqual(["local:c"]);
  });

  it("proposes nothing the check would not, and lists every file until one is picked", () => {
    const tie = { ...punk(), fix: null };
    const choice = startingChoice(tie, punkNow());
    expect(choice.pick).toBeNull();
    const rows = rowsOf(tie, punkNow(), choice);
    expect(rows).toHaveLength(3);
    expect(rows.every((row) => row.next === null && row.edits.length === 0)).toBe(true);
  });

  it("writes an artist's name to the album artist too when that is misspelled the same way", () => {
    const entry = issue("near_duplicate_artist", "Blue Öyster Cult", {
      files: ["local:a", "local:b", "local:c"],
      values: [
        { value: "Blue Öyster Cult", count: 1, files: ["local:a"] },
        { value: "Blue Oyster Cult", count: 2, files: ["local:b", "local:c"] },
      ],
    });
    const files = now(
      indexed("local:a", { artists: ["Blue Öyster Cult"], album_artist: "Blue Öyster Cult" }),
      indexed("local:b", { artists: ["Blue Oyster Cult"], album_artist: "Various Artists" }),
      // More than one artist: the list has to be looked at in the editor.
      indexed("local:c", { artists: ["Blue Oyster Cult", "Guest"] }),
    );
    expect(editsOf(rowsOf(entry, files, picking({ pick: "Blue Oyster Cult" })), new Set())).toEqual([
      edit("a", { artists: { set: ["Blue Oyster Cult"] }, albumArtist: { set: "Blue Oyster Cult" } }),
    ]);
    const rows = rowsOf(entry, files, picking({ pick: "Blue Öyster Cult" }));
    expect(rows.map((row) => row.locked)).toEqual([null, "several"]);
    expect(editsOf(rows, new Set())).toEqual([edit("b", { artists: { set: ["Blue Öyster Cult"] } })]);
  });

  it("counts spellings that differ only by the space around them as one, and still corrects them", () => {
    const entry = issue("near_duplicate_album_title", "Help!", {
      files: ["local:a", "local:b"],
      values: [
        { value: "Help!", count: 1, files: ["local:a"] },
        { value: "Help! ", count: 1, files: ["local:b"] },
      ],
    });
    expect(optionsOf(entry)).toEqual([{ value: "Help!", count: 2 }]);
    const rows = rowsOf(entry, now(indexed("local:a"), indexed("local:b")), picking({ pick: "Help!" }));
    expect(editsOf(rows, new Set())).toEqual([edit("b", { album: { set: "Help!" } })]);
  });
});

describe("files of an album that disagree", () => {
  const years = (over: Partial<TagHealthIssue> = {}) =>
    issue("inconsistent_year", "Smash", {
      files: ["local:a", "local:b", "local:c"],
      values: [
        { value: "1994", count: 1, files: ["local:a"] },
        { value: "2008", count: 1, files: ["local:b"] },
        { value: null, count: 1, files: ["local:c"] },
      ],
      ...over,
    });
  const files = now(indexed("local:a"), indexed("local:b"), indexed("local:c"));

  it("offers the values found, never an empty one, and takes another", () => {
    expect(optionsOf(years()).map((option) => option.value)).toEqual(["1994", "2008"]);
    expect(takesOther(years())).toBe(true);
    const rows = rowsOf(years(), files, picking({ pick: "1994" }));
    expect(rows.map((row) => [row.key, row.old])).toEqual([
      ["local:b", "2008"],
      ["local:c", null],
    ]);
    const typed = rowsOf(years(), files, picking({ other: true, typed: " 1995 " }));
    expect(editsOf(typed, new Set())).toHaveLength(3);
    expect(typed[0].edits[0].change).toEqual({ year: { set: "1995" } });
  });

  it("takes only a value the field can hold", () => {
    const target = (entry: TagHealthIssue, typed: string) => targetOf(entry, "pick", picking({ other: true, typed }));
    expect(target(years(), "19")).toBeNull();
    expect(target(years(), "soon")).toBeNull();
    const totals = { ...years(), kind: "inconsistent_disc_total" as const };
    expect(target(totals, "2")).toBe("2");
    expect(target(totals, "0")).toBeNull();
    const genres = { ...years(), kind: "inconsistent_genre" as const };
    expect(target(genres, "Rock ;  Pop;")).toBe("Rock; Pop");
    expect(target(genres, " ; ")).toBeNull();
    const rows = rowsOf(genres, files, picking({ other: true, typed: "Rock; Pop" }));
    expect(rows[0].edits[0].change).toEqual({ genres: { set: ["Rock", "Pop"] } });
  });

  it("gives discs of different lengths each their own total", () => {
    const totals = issue("inconsistent_track_total", "Double", { files: ["local:a", "local:b"], values: years().values });
    const discs = now(indexed("local:a", { disc_number: 1, track_total: 10 }), indexed("local:b", { disc_number: 2, track_total: 12 }));
    expect(modeOf(totals, discs)).toBe("each");
    expect(modeOf(totals, now(indexed("local:a"), indexed("local:b")))).toBe("pick");
    const both = { ...totals, fix: fix("most_common_value", [edit("a", { trackTotal: { set: 11 } })]) };
    expect(modeOf(both, discs)).toBe("set");
  });
});

describe("something missing", () => {
  it("writes one typed value to every file, or the one the check suggests", () => {
    const entry = issue("missing_album_artist", "Mixed", {
      files: ["local:a", "local:b"],
      fix: fix("set_album_artist", [edit("a", { albumArtist: { set: "The Beatles" } })], { value: "The Beatles" }),
    });
    const files = now(indexed("local:a"), indexed("local:b"));
    expect(modeOf(entry, files)).toBe("type");
    const choice = startingChoice(entry, files);
    expect(choice.typed).toBe("The Beatles");
    const rows = rowsOf(entry, files, choice);
    expect(rows).toHaveLength(2);
    // The check left one file out on purpose: it starts without its tick.
    expect(startingOff(entry, rows)).toEqual(["local:b"]);
    expect(rowsOf(entry, files, picking({ typed: "" })).every((row) => row.next === null)).toBe(true);
  });

  it("fills titles in from the files' names, each with a field of its own", () => {
    const entry = issue("missing_title", "Nevermind", { files: ["local:a", "local:b"] });
    const files = now(
      indexed("local:a", { title: null, file_name: "01 - In Bloom.flac" }),
      indexed("local:b", { title: null, file_name: "02 - Breed.flac", editable: false }),
    );
    const choice = startingChoice(entry, files);
    expect(choice.own).toEqual({ "local:a": "In Bloom", "local:b": "Breed" });
    const rows = rowsOf(entry, files, choice);
    expect(rows.map((row) => row.title)).toEqual(["01 - In Bloom.flac", "02 - Breed.flac"]);
    expect(rows[1].locked).toBe("meta");
    expect(editsOf(rows, new Set())).toEqual([edit("a", { title: { set: "In Bloom" } })]);
    expect(editsOf(rowsOf(entry, files, { ...choice, own: { "local:a": "  " } }), new Set())).toEqual([]);
  });

  it("reads a title out of a file name without eating a number that belongs to it", () => {
    const title = (file_name: string, over: Partial<IndexedTags> = {}) => titleFromName(indexed("local:a", { file_name, ...over }));
    expect(title("03 - Run With The Pack.flac")).toBe("Run With The Pack");
    expect(title("1-07. Money.mp3")).toBe("Money");
    expect(title("07 Money.mp3", { track_number: 7 })).toBe("Money");
    expect(title("99 Luftballons.mp3")).toBe("99 Luftballons");
    expect(title("The Beatles - Help!.flac")).toBe("Help!");
    expect(title("04_come_together.ogg")).toBe("come together");
    expect(title("1979.flac")).toBe("1979");
    expect(title("Mr. Brightside.flac")).toBe("Mr. Brightside");
  });

  it("numbers in order as a whole, with what each file has now, files outside the issue too", () => {
    const entry = issue("missing_track_number", "Reality", {
      files: ["local:b"],
      fix: fix("number_in_order", [edit("a", { trackNumber: { set: 4 } }), edit("b", { trackNumber: { set: 5 } })]),
    });
    const files = now(indexed("local:a", { track_number: 3 }), indexed("local:b", { track_number: null }));
    expect(modeOf(entry, files)).toBe("set");
    expect(rowsOf(entry, files, picking()).map((row) => [row.old, row.next])).toEqual([
      ["3", "4"],
      [null, "5"],
    ]);
  });

  it("asks for each number when the check has no order to offer, and writes only the new ones", () => {
    const entry = issue("duplicate_track_number", "Reality", { files: ["local:a", "local:b"] });
    const files = now(indexed("local:a", { track_number: 3 }), indexed("local:b", { track_number: 3 }));
    const choice = startingChoice(entry, files);
    expect(choice.own).toEqual({ "local:a": "3", "local:b": "3" });
    const rows = rowsOf(entry, files, { ...choice, own: { "local:a": "3", "local:b": "4" } });
    expect(editsOf(rows, new Set())).toEqual([edit("b", { trackNumber: { set: 4 } })]);
    expect(editsOf(rowsOf(entry, files, { ...choice, own: { "local:b": "four" } }), new Set())).toEqual([]);
  });
});

describe("a missing cover", () => {
  const entry = () => issue("missing_cover", "Zeit", { files: ["local:a", "local:b"], fix: FIXES.folderImage() });
  const picked: PickedCover = { token: "tok", mime: "image/png", size: 9, preview: "data:image/png;base64,AA" };

  it("shows the folder's image for the files that have one", () => {
    const files = now(indexed("local:a", { cover: "folder" }), indexed("local:b", { cover: "folder" }));
    const rows = rowsOf(entry(), files, startingChoice(entry(), files));
    expect(rows[0].art).toBeNull();
    expect(rows[0].picture).toEqual({ art: "local:art-abbey" });
    expect(editsOf(rows, new Set())).toEqual(FIXES.folderImage().edits);
  });

  it("writes the chosen image by its token, and nothing before there is one", () => {
    const files = now(indexed("local:a", { cover: "none", art: null }));
    const bare = { ...entry(), fix: null };
    expect(startingChoice(bare, files).cover).toBe("file");
    expect(editsOf(rowsOf(bare, files, picking({ cover: "file" })), new Set())).toEqual([]);
    const rows = rowsOf(bare, files, picking({ cover: "file", picked }));
    expect(rows[0].picture).toEqual({ preview: picked.preview });
    expect(rows[0].edits).toEqual([edit("a", { frontCover: { set: { source: "file", token: "tok" } } })]);
  });
});

describe("the open row", () => {
  function rig(over: Partial<TagBenchDeps> = {}) {
    const deps: TagBenchDeps = {
      read: vi.fn(async (refs: TrackRef[]) => refs.map((ref) => punkNow().get(ref) ?? indexed(ref))),
      pickCover: vi.fn(async () => null),
      ...over,
    };
    return { bench: createTagBench(deps), deps };
  }

  it("reads the files the issue and its fix name, and counts the ticked ones", async () => {
    const { bench, deps } = rig();
    const entry = punk();
    const reading = bench.open({ ...entry, fix: fix("most_common_spelling", [...(entry.fix?.edits ?? []), edit("z", {})], { value: "Punk Rock" }) });
    expect(bench.loaded).toBe(false);
    expect(bench.rows).toEqual([]);
    await reading;
    expect(deps.read).toHaveBeenCalledWith(["local:a", "local:b", "local:c", "local:z"]);
    expect([bench.ticked, bench.total, bench.already]).toEqual([1, 1, 2]);

    bench.pick("Punk-Rock");
    expect([bench.ticked, bench.total, bench.already]).toEqual([2, 2, 1]);
    bench.toggle("local:a");
    expect(bench.edits.map((entry) => entry.ref)).toEqual(["local:c"]);
    bench.toggleAll();
    expect(bench.ticked).toBe(2);
    bench.toggleAll();
    expect(bench.edits).toEqual([]);
    // Another choice changes the rows, so all of them are in again.
    bench.pick("Punk Rock");
    expect(bench.ticked).toBe(1);
  });

  it("still offers the check's own edits when the files cannot be read", async () => {
    const { bench } = rig({ read: async () => Promise.reject(new Error("closed")) });
    await bench.open(punk());
    expect(bench.rows[0].title).toBe(t("tagHealth.file.unknown"));
    expect(bench.edits).toEqual(punk().fix?.edits);
  });

  it("keeps the choice when the report is read again, and closes when its issue is gone", async () => {
    const { bench } = rig();
    await bench.open(punk());
    bench.pick("Punk-Rock");
    const fewer = { ...punk(), files: ["local:a", "local:b"] as TrackRef[] };
    await bench.sync([fewer], []);
    expect(bench.choice.pick).toBe("Punk-Rock");
    expect(bench.issue).toBe(fewer);
    await bench.sync([issue("missing_title", "Another")], []);
    expect(bench.key).toBe("");
  });

  it("opens on the new report when one arrives while its files are being read", async () => {
    const { bench } = rig();
    const opening = bench.open(punk());
    const next = punk();
    await Promise.all([opening, bench.sync([next], [])]);
    expect(bench.issue).toBe(next);
    expect(bench.choice.pick).toBe("Punk Rock");
    expect(bench.edits).toEqual(next.fix?.edits);
  });

  it("drops an answer that belongs to a row closed since", async () => {
    const { bench } = rig();
    const first = bench.open(punk());
    const other = issue("missing_year", "Other", { files: ["local:z"] });
    const second = bench.open(other);
    await Promise.all([first, second]);
    expect(bench.key).toBe(issueKey(other));
    expect([...bench.now.keys()]).toEqual(["local:z"]);
  });

  it("leaves the choice alone when the file dialog is cancelled", async () => {
    const { bench } = rig();
    await bench.open(issue("missing_cover", "Zeit", { files: ["local:a", "local:b"], fix: FIXES.folderImage() }));
    await bench.pickImage();
    expect(bench.choice.cover).toBe("folder");
  });

  it("lists the likely compilations, an album each, and writes the ticked ones", async () => {
    const album = (label: string, id: string) =>
      issue("maybe_compilation", label, { artist: "Kansas", subject: `local:${id}`, files: [`local:${id}`], fix: FIXES.compilation(id) });
    const hints = [album("Greatest Hits", "k"), album("The Hits", "h")];
    expect(albumRows(hints)[0]).toMatchObject({ title: "Greatest Hits", old: t("table.column.album"), next: t("tagEditor.field.compilation") });
    const { bench } = rig();
    bench.openAlbums(hints);
    expect([bench.key, bench.mode, bench.total]).toEqual([ALBUMS_KEY, "albums", 2]);
    bench.toggle(issueKey(hints[0]));
    expect(bench.edits).toEqual(FIXES.compilation("h").edits);
    await bench.sync([], []);
    expect(bench.key).toBe("");
  });

  it("splits a genre list by the picks, starting with the check's", async () => {
    const entry = issue("several_genres", "", {
      files: ["local:a", "local:b"],
      values: [
        { value: "Pop, Rock, Metal", count: 1, files: ["local:a"], parts: [{ name: "Pop", keep: false }, { name: "Rock", keep: false }, { name: "Metal", keep: true }] },
        { value: "Hard Rock/AOR", count: 1, files: ["local:b"], parts: [{ name: "Hard Rock", keep: true }, { name: "AOR", keep: true }] },
      ],
    });
    const { bench } = rig();
    await bench.open(entry);
    expect(bench.mode).toBe("genres");
    // Picked last, still written in the value's own order.
    bench.togglePick(0, "Rock");
    bench.togglePick(1, "AOR");
    expect(bench.edits).toEqual([edit("a", { genres: { set: ["Rock", "Metal"] } }), edit("b", { genres: { set: ["Hard Rock"] } })]);
    bench.togglePick(1, "Hard Rock");
    expect(bench.edits.map((change) => change.ref)).toEqual(["local:a"]);
  });

  it("has nothing to write for files the editor leaves alone", () => {
    const entry = issue("not_reliable", "Odd files");
    expect(modeOf(entry, nothing)).toBe("locked");
    const rows = rowsOf(entry, nothing, picking());
    expect(rows.every((row) => row.locked === "meta")).toBe(true);
    expect(editsOf(rows, new Set())).toEqual([]);
  });
});
