import { describe, expect, it } from "vitest";
import { genreEnding, matchGenres } from "./genreMatch";

const genres = [
  ["Hard Rock", 226],
  ["Heavy Metal", 49],
  ["Metal", 105],
  ["Pop", 247],
  ["Pop Rock", 9],
  ["Punk Rock", 73],
  ["Rock", 306],
  ["Rock & Roll", 45],
  ["Électro", 3],
].map(([name, tracks]) => ({ name: name as string, tracks: tracks as number, albums: 1 }));

const found = (query: string) => matchGenres(genres, query).map((genre) => genre.name);

describe("the genres a filter offers", () => {
  it("are those with every word typed, the exact one first, then the largest", () => {
    expect(found("rock")).toEqual(["Rock", "Hard Rock", "Punk Rock", "Rock & Roll", "Pop Rock"]);
    expect(found("met")).toEqual(["Metal", "Heavy Metal"]);
    expect(found("rock pu")).toEqual(["Punk Rock"]);
    expect(found("ROCK & ROLL")).toEqual(["Rock & Roll"]);
    expect(found("electro")).toEqual(["Électro"]);
  });

  it("put the largest first by what the page counts", () => {
    const byAlbums = genres.map((genre, index) => ({ ...genre, albums: index }));
    expect(matchGenres(byAlbums, "metal", (genre) => genre.albums).map((genre) => genre.name)).toEqual(["Metal", "Heavy Metal"]);
    expect(matchGenres(byAlbums, "ro", (genre) => genre.albums).map((genre) => genre.name)).toEqual([
      "Rock & Roll",
      "Rock",
      "Punk Rock",
      "Pop Rock",
      "Hard Rock",
    ]);
  });

  it("start at a word, and only the last word may be half typed", () => {
    expect(found("ock")).toEqual([]);
    expect(found("ha rock")).toEqual([]);
    expect(found("night")).toEqual([]);
    expect(found("")).toEqual([]);
    expect(found(" - ")).toEqual([]);
  });
});

describe("the end of a genre's name written after the text", () => {
  it("is what the text has not said yet, whatever its case, and nothing for a name that starts otherwise", () => {
    expect(genreEnding("Metal", "MET")).toBe("al");
    expect(genreEnding("Hard Rock", "hard ")).toBe("Rock");
    expect(genreEnding("Metal", "metal")).toBe("");
    expect(genreEnding("Heavy Metal", "met")).toBe("");
    expect(genreEnding("Metal", "")).toBe("");
  });
});
