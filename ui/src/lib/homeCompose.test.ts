import { describe, expect, it } from "vitest";
import type { LocalMixShelf, PageItem, PageSection } from "./api";
import {
  composeHome,
  homeMixes,
  isPersonalSection,
  localHome,
  splitHomeSections,
  tidalHome,
  type HomeBlock,
  type HomeInput,
} from "./homeCompose";

function shelf(kind: LocalMixShelf["kind"], id = kind as string): LocalMixShelf {
  return { id, kind, parts: {}, track_count: 40, covers: [], artists: [] };
}

function item(id: string, type: string): PageItem {
  return { id, title: `T${id}`, item_type: type };
}

function section(kind: string, items: PageItem[], title = "Row"): PageSection {
  return { title, kind, items };
}

const HOME_ORDER = [
  shelf("recent"),
  shelf("on_repeat"),
  shelf("rediscover"),
  shelf("never_played"),
  shelf("decade", "decade:1990"),
  shelf("genre", "genre:jazz"),
];

function compose(patch: Partial<HomeInput>): HomeBlock[] {
  return composeHome({
    local: "on",
    tidal: "live",
    shelves: HOME_ORDER,
    shelvesLoaded: true,
    sound: null,
    ...patch,
  });
}

const outline = (blocks: HomeBlock[]) => blocks.map((block) => block.kind);

describe("the sources' states", () => {
  const info = (key: string, state: string) => ({ key, state }) as never;

  it("calls Local on while it is ready or its drive is away, and off otherwise", () => {
    expect(localHome([info("local", "ready")])).toBe("on");
    expect(localHome([info("local", "unavailable")])).toBe("on");
    for (const state of ["needs_setup", "disabled", "error", "offline", "signed_out"]) {
      expect(localHome([info("local", state)]), state).toBe("off");
    }
    expect(localHome([info("tidal", "ready")])).toBe("off");
    expect(localHome([])).toBe("off");
  });

  it("reads TIDAL as off, signed out or live; an unread source list is TIDAL's, as before sources existed", () => {
    expect(tidalHome([info("tidal", "disabled")], true)).toBe("off");
    expect(tidalHome([info("tidal", "ready")], false)).toBe("signed_out");
    expect(tidalHome([info("tidal", "ready")], true)).toBe("live");
    expect(tidalHome([], true)).toBe("live");
  });
});

describe("composeHome", () => {
  it("puts Local's one row first, TIDAL's personal rows next, TIDAL's editorial last", () => {
    expect(outline(compose({}))).toEqual(["local-mixes", "tidal-personal", "tidal-editorial"]);
  });

  it("is TIDAL's Home with Local off", () => {
    expect(outline(compose({ local: "off", shelves: [], shelvesLoaded: false }))).toEqual([
      "tidal-personal",
      "tidal-editorial",
    ]);
    // Even if mixes were somehow loaded, Local off shows none of them.
    expect(outline(compose({ local: "off" }))).toEqual(["tidal-personal", "tidal-editorial"]);
  });

  it("shows Local's row and one invitation when TIDAL is signed out, and the row alone with TIDAL off", () => {
    expect(outline(compose({ tidal: "signed_out" }))).toEqual(["local-mixes", "tidal-invite"]);
    expect(outline(compose({ tidal: "off" }))).toEqual(["local-mixes"]);
  });

  it("says there are no mixes yet only once the shelves have loaded and none exist", () => {
    expect(outline(compose({ shelves: [], shelvesLoaded: true, tidal: "off" }))).toEqual(["local-empty"]);
    expect(outline(compose({ shelves: [], shelvesLoaded: false, tidal: "off" }))).toEqual([]);
    expect(outline(compose({ shelves: [], shelvesLoaded: true }))).toEqual([
      "local-empty",
      "tidal-personal",
      "tidal-editorial",
    ]);
    // A mix by sound is a mix.
    const sound = { shelves: [shelf("flow", "flow:calm")], analysed: 7, needed: 7 };
    expect(outline(compose({ shelves: [], sound, tidal: "off" }))).toEqual(["local-mixes"]);
  });

  it("picks a few of each kind for the row: what is played, what fits it by sound, then ways into the rest", () => {
    const many = (kind: LocalMixShelf["kind"], count: number) =>
      Array.from({ length: count }, (_, index) => shelf(kind, `${kind}:${index}`));
    const shelves = [
      shelf("recent"),
      shelf("on_repeat"),
      shelf("never_played"),
      ...many("decade", 5),
      ...many("genre", 5),
      ...many("artist", 12),
    ];
    const sound = { shelves: [...many("similar", 2), ...many("flow", 3)], analysed: 7, needed: 7 };
    expect(homeMixes(shelves, sound).map((mix) => mix.id)).toEqual([
      "on_repeat",
      "recent",
      "similar:0",
      "similar:1",
      "never_played",
      "flow:0",
      "flow:1",
      "flow:2",
      "genre:0",
      "genre:1",
      "decade:0",
      "decade:1",
    ]);
    expect(homeMixes(shelves, null)).toHaveLength(7);
  });

  it("shows nothing at all when no source can answer", () => {
    expect(compose({ local: "off", tidal: "off", shelves: [], shelvesLoaded: false })).toEqual([]);
  });

  it("invites a sign-in even with Local off (never TIDAL's full sign-in page)", () => {
    expect(outline(compose({ local: "off", tidal: "signed_out", shelves: [], shelvesLoaded: false }))).toEqual([
      "tidal-invite",
    ]);
  });
});

describe("classifying TIDAL's home rows (the module type and the item types, never the title)", () => {
  const mixes = [item("m1", "MIX"), item("m2", "MIX_LIST"), item("m3", "MIX")];

  it("treats a mix row as personal when its module type and most of its items say mix", () => {
    expect(isPersonalSection(section("MIX_LIST", mixes))).toBe(true);
    expect(isPersonalSection(section("mix_list", mixes))).toBe(true);
    expect(isPersonalSection(section("MIX_LIST", [...mixes, item("a1", "ALBUM")]))).toBe(true);
  });

  it("sends everything it cannot classify to editorial", () => {
    // The module type alone, or the item types alone, is not enough.
    expect(isPersonalSection(section("MIX_LIST", [item("a1", "ALBUM"), item("a2", "ALBUM")]))).toBe(false);
    expect(isPersonalSection(section("PLAYLIST_LIST", mixes))).toBe(false);
    // An unknown or empty module type, and an empty row.
    expect(isPersonalSection(section("", mixes))).toBe(false);
    expect(isPersonalSection(section("SOMETHING_NEW", mixes))).toBe(false);
    expect(isPersonalSection(section("MIX_LIST", []))).toBe(false);
    // The words of a title never decide.
    expect(isPersonalSection(section("PLAYLIST_LIST", [item("p1", "PLAYLIST")], "Your daily mixes"))).toBe(false);
  });

  it("splits a home in order, and drops the items another personal shelf already shows", () => {
    const home = [
      section("FEATURED_PROMOTIONS", [item("f1", "ALBUM")], "Featured"),
      section("MIX_LIST", mixes, "Mixes"),
      section("ALBUM_LIST", [item("a1", "ALBUM")], "New"),
    ];
    const plain = splitHomeSections(home);
    expect(plain.personal.map((s) => s.title)).toEqual(["Mixes"]);
    expect(plain.editorial.map((s) => s.title)).toEqual(["Featured", "New"]);

    const deduped = splitHomeSections(home, new Set(["m1", "m2"]));
    expect(deduped.personal[0].items.map((i) => i.id)).toEqual(["m3"]);
    // A personal row with nothing left is dropped, not shown empty, and not moved to editorial.
    const gone = splitHomeSections(home, new Set(["m1", "m2", "m3"]));
    expect(gone.personal).toEqual([]);
    expect(gone.editorial.map((s) => s.title)).toEqual(["Featured", "New"]);
  });
});
