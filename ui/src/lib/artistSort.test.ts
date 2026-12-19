import { describe, expect, it } from "vitest";
import type { Artist } from "./api";
import { OTHER_SECTION, SECTION_KEYS, groupArtists, sectionOf, sortName, visibleArtists } from "./artistSort";

function artist(id: number, name: string): Artist {
  return { id, name, picture: null };
}

describe("visibleArtists", () => {
  const artists = [artist(1, "Radiohead"), artist(2, "arctic monkeys"), artist(3, "Björk")];

  it("returns every artist in name order by default", () => {
    expect(visibleArtists(artists, "", "name").map((a) => a.name)).toEqual([
      "arctic monkeys",
      "Björk",
      "Radiohead",
    ]);
  });

  it("sorts descending when asked", () => {
    expect(visibleArtists(artists, "", "name-desc").map((a) => a.name)).toEqual([
      "Radiohead",
      "Björk",
      "arctic monkeys",
    ]);
  });

  it("filters case-insensitively on a trimmed query", () => {
    expect(visibleArtists(artists, "  MONKEY ", "name").map((a) => a.name)).toEqual([
      "arctic monkeys",
    ]);
  });

  it("folds punctuation and accents: AC DC finds AC/DC, bjork finds Björk", () => {
    const list = [...artists, artist(4, "AC/DC")];
    expect(visibleArtists(list, "AC DC", "date").map((a) => a.name)).toEqual(["AC/DC"]);
    expect(visibleArtists(list, "acdc", "date").map((a) => a.name)).toEqual(["AC/DC"]);
    expect(visibleArtists(list, "bjork", "date").map((a) => a.name)).toEqual(["Björk"]);
  });

  it("returns nothing when the query matches nothing", () => {
    expect(visibleArtists(artists, "zzz", "name")).toEqual([]);
  });

  it("does not mutate the input array", () => {
    const input = [...artists];
    visibleArtists(input, "", "name-desc");
    expect(input).toEqual(artists);
  });

  it("keeps the API order in date-added mode", () => {
    expect(visibleArtists(artists, "", "date").map((a) => a.name)).toEqual([
      "Radiohead",
      "arctic monkeys",
      "Björk",
    ]);
    expect(visibleArtists(artists, "bj", "date").map((a) => a.name)).toEqual(["Björk"]);
  });
});

describe("groupArtists", () => {
  it("groups consecutive artists by folded initial", () => {
    const list = [
      artist(1, "AC/DC"),
      artist(2, "Ado"),
      artist(3, "Aerosmith"),
      artist(4, "Björk"),
      artist(5, "bad company"),
    ];
    expect(groupArtists(list).map((g) => [g.letter, g.artists.length])).toEqual([
      ["A", 3],
      ["B", 2],
    ]);
  });

  it("folds diacritics and buckets non-letters under #", () => {
    expect(groupArtists([artist(1, "Ólafur"), artist(2, "3 Doors Down")]).map((g) => g.letter)).toEqual([
      "O",
      "#",
    ]);
  });

  it("preserves descending order for Z-A groups", () => {
    const list = [artist(1, "Zoo"), artist(2, "Yes"), artist(3, "XTC")];
    expect(groupArtists(list).map((g) => g.letter)).toEqual(["Z", "Y", "X"]);
  });

  /// Two sections with one key made the index throw (Svelte refuses a repeated key):
  /// numbers sort first, other scripts last, and Ø or Ł fell between letters, all "#".
  it("never repeats a section, whatever the names", () => {
    const names = ["Aerosmith", "10cc", "2Pac", "!!!", "Кино", "坂本龍一", "Ølkonsum", "Łona", "Björk", "Lynyrd Skynyrd"];
    const sorted = visibleArtists(
      names.map((name, i) => artist(i, name)),
      "",
      "name",
    );
    const keys = groupArtists(sorted).map((g) => g.letter);
    expect(keys).toEqual(["#", "A", "B", "L", "O", OTHER_SECTION]);
    expect(new Set(keys).size).toBe(keys.length);
    // An unsorted list still gives each section once.
    expect(groupArtists([artist(1, "Abba"), artist(2, "Blur"), artist(3, "Air")]).map((g) => g.letter)).toEqual([
      "A",
      "B",
    ]);
  });
});

describe("the name index's sections", () => {
  const names = (list: string[], mode: "name" | "name-desc" = "name") =>
    visibleArtists(
      list.map((name, i) => artist(i, name)),
      "",
      mode,
    ).map((a) => a.name);

  it("files a leading The under the next word, keeping the name as it is", () => {
    expect(sortName("The Animals")).toBe("Animals");
    expect(sortName("the beatles")).toBe("beatles");
    expect(sortName("The The")).toBe("The");
    expect(sortName("Theatre of Tragedy")).toBe("Theatre of Tragedy");
    expect(names(["Björk", "The Animals", "Aerosmith", "Talking Heads"])).toEqual([
      "Aerosmith",
      "The Animals",
      "Björk",
      "Talking Heads",
    ]);
    expect(sectionOf("The Rolling Stones")).toBe("R");
  });

  it("puts numbers and symbols first under #, in number order, and last from Z to A", () => {
    expect(names(["Abba", "50 Cent", "10cc", "2Pac", "!!!"])).toEqual(["!!!", "2Pac", "10cc", "50 Cent", "Abba"]);
    expect(names(["Abba", "2Pac"], "name-desc")).toEqual(["Abba", "2Pac"]);
    expect(sectionOf("2Pac")).toBe("#");
    expect(sectionOf("...And You Will Know Us")).toBe("#");
  });

  it("files a Latin letter with no plain form under the letter it sorts with", () => {
    expect(sectionOf("Ølkonsum")).toBe("O");
    expect(sectionOf("Łona")).toBe("L");
    expect(sectionOf("Ærøskøbing")).toBe("A");
    expect(sectionOf("Ólafur Arnalds")).toBe("O");
  });

  it("puts every other script together after Z", () => {
    expect(sectionOf("Кино")).toBe(OTHER_SECTION);
    expect(sectionOf("坂本龍一")).toBe(OTHER_SECTION);
    expect(names(["坂本龍一", "Zappa", "Кино", "Abba"]).slice(0, 2)).toEqual(["Abba", "Zappa"]);
    expect(SECTION_KEYS).toHaveLength(28);
    expect(SECTION_KEYS[0]).toBe("#");
    expect(SECTION_KEYS[27]).toBe(OTHER_SECTION);
  });
});
