import { describe, expect, it } from "vitest";
import type { LocalMixShelf, PageItem, PageSection } from "./api";
import {
  composeHome,
  isPersonalSection,
  localHome,
  splitHomeSections,
  tidalHome,
  type HomeBlock,
  type HomeInput,
} from "./homeCompose";

function shelf(kind: LocalMixShelf["kind"], id = kind as string): LocalMixShelf {
  return { id, kind, parts: {}, track_count: 40, covers: [] };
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
    analysisOn: null,
    analysis: null,
    ...patch,
  });
}

/// The blocks as one readable line: `local:fresh(2)` is a shelf row with two cards.
function outline(blocks: HomeBlock[]): string[] {
  return blocks.map((block) =>
    block.kind === "local-shelves" ? `local:${block.part}(${block.shelves.map((s) => s.kind).join(",")})` : block.kind,
  );
}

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
  it("puts Local's fresh shelves first, TIDAL's personal rows next, the other Local shelves after, TIDAL's editorial last", () => {
    expect(outline(compose({}))).toEqual([
      "local:fresh(recent,on_repeat)",
      "tidal-personal",
      "local:more(rediscover,never_played,decade,genre)",
      "tidal-editorial",
    ]);
  });

  it("is today's Home with Local off: TIDAL's personal rows, then its editorial rows", () => {
    expect(outline(compose({ local: "off", shelves: [], shelvesLoaded: false }))).toEqual([
      "tidal-personal",
      "tidal-editorial",
    ]);
    // Even if shelves were somehow loaded, Local off shows none of them.
    expect(outline(compose({ local: "off" }))).toEqual(["tidal-personal", "tidal-editorial"]);
  });

  it("shows Local's shelves and one invitation when TIDAL is signed out", () => {
    expect(outline(compose({ tidal: "signed_out" }))).toEqual([
      "local:fresh(recent,on_repeat)",
      "local:more(rediscover,never_played,decade,genre)",
      "tidal-invite",
    ]);
  });

  it("shows Local's shelves alone when TIDAL is off", () => {
    expect(outline(compose({ tidal: "off" }))).toEqual([
      "local:fresh(recent,on_repeat)",
      "local:more(rediscover,never_played,decade,genre)",
    ]);
  });

  it("leaves out a part with no shelf, keeping the order of the rest", () => {
    const onlyMore = [shelf("genre", "genre:jazz")];
    expect(outline(compose({ shelves: onlyMore }))).toEqual(["tidal-personal", "local:more(genre)", "tidal-editorial"]);
    const onlyFresh = [shelf("on_repeat")];
    expect(outline(compose({ shelves: onlyFresh }))).toEqual([
      "local:fresh(on_repeat)",
      "tidal-personal",
      "tidal-editorial",
    ]);
  });

  it("says there are no mixes yet only once the shelves have loaded and none exist", () => {
    expect(outline(compose({ shelves: [], shelvesLoaded: true, tidal: "off" }))).toEqual(["local-empty"]);
    expect(outline(compose({ shelves: [], shelvesLoaded: false, tidal: "off" }))).toEqual([]);
    expect(outline(compose({ shelves: [], shelvesLoaded: true }))).toEqual([
      "local-empty",
      "tidal-personal",
      "tidal-editorial",
    ]);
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
