import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { LibraryChoice, type Dated } from "./library.svelte";
import { LOCAL, TIDAL } from "./pageFixture";
import { Sources, type Source } from "./sources.svelte";

const both = { pick: (wanted: Source) => wanted };
const tile = (title: string, subtitle = "", patch: Partial<Dated> = {}): Dated => ({
  key: title,
  title,
  subtitle,
  image: "",
  round: false,
  route: null,
  track: null,
  ...patch,
});
const names = (tiles: Dated[]) => tiles.map((it) => it.title);

let kept: Map<string, string>;
beforeEach(() => {
  kept = new Map();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => kept.get(key) ?? null,
    setItem: (key: string, value: string) => void kept.set(key, value),
  });
});
afterEach(() => vi.unstubAllGlobals());

describe("what the Library shows", () => {
  it("is another shelf for each source, and all of it is kept", () => {
    const choice = new LibraryChoice(both);
    expect([choice.source, choice.shelf, choice.sort]).toEqual(["tidal", "playlists", "recent"]);
    choice.show("albums");
    choice.sortBy("artist");
    choice.use("local");
    choice.show("artists");
    const again = new LibraryChoice(both);
    expect([again.source, again.shelf, again.sort]).toEqual(["local", "artists", "recent"]);
    again.use("tidal");
    expect([again.shelf, again.sort, again.albumOrder]).toEqual(["albums", "artist", { sort: "artist", direction: "ascending" }]);
  });

  it("falls back when what was kept makes no sense", () => {
    kept.set("oxi.library", '{"source":"moon","shelves":{"local":"playlists"},"sorts":{"playlists":"artist"}}');
    const choice = new LibraryChoice(both);
    expect([choice.source, choice.shelf, choice.sort]).toEqual(["tidal", "playlists", "recent"]);
    choice.use("local");
    expect(choice.shelf).toBe("albums");
  });

  it("follows the only source there is, and comes back to the chosen one", () => {
    const sources = new Sources({ getSources: async () => [] });
    sources.list = [TIDAL, LOCAL];
    const choice = new LibraryChoice(sources);
    choice.use("local");
    sources.list = [TIDAL];
    expect([choice.source, choice.shelf]).toEqual(["tidal", "playlists"]);
    sources.list = [TIDAL, LOCAL];
    expect([choice.source, choice.shelf]).toEqual(["local", "albums"]);
  });
});

describe("TIDAL's shelves", () => {
  const sorted = (sort: "recent" | "name" | "artist", tiles: Dated[]) => {
    const choice = new LibraryChoice(both);
    choice.show("albums");
    choice.sortBy(sort);
    return names(choice.sorted(tiles, "en"));
  };

  it("are newest first where TIDAL says when", () => {
    const [old, late] = ["2024-01-02T00:00:00Z", "2026-05-01T00:00:00Z"];
    expect(sorted("recent", [tile("a", "", { added: old }), tile("b", "", { added: late })])).toEqual(["b", "a"]);
    expect(sorted("recent", [tile("z"), tile("a")])).toEqual(["z", "a"]);
  });

  it("go by name as people read it, folders first", () => {
    const tiles = [tile("Track 10"), tile("élan"), tile("Track 2"), tile("Zoo", "", { folder: true }), tile("Fog")];
    expect(sorted("name", tiles)).toEqual(["Zoo", "élan", "Fog", "Track 2", "Track 10"]);
  });

  it("go by artist, then by title", () => {
    expect(sorted("artist", [tile("Post", "Björk"), tile("Loud", "Zed"), tile("Debut", "Björk")])).toEqual(["Debut", "Post", "Loud"]);
  });
});
