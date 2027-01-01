import { describe, expect, it } from "vitest";
import {
  bottomAfterScroll,
  bottomReturns,
  bottomSettles,
  endsOpen,
  Finger,
  meaning,
  swiped,
  SWIPES,
  tabRule,
  type SwipeRule,
} from "./gestures";

const down = () => new Finger(1, 100, 100, 0);

describe("a finger", () => {
  it("decides after 8 px, for the longer way", () => {
    const sideways = down();
    expect(sideways.move(107, 100, 16)).toBe(false);
    expect(sideways.axis).toBeNull();
    expect(sideways.dx).toBe(0);
    expect(sideways.move(109, 104, 32)).toBe(true);
    expect(sideways.axis).toBe("x");
    expect(sideways.sign).toBe(1);

    const up = down();
    up.move(103, 91, 16);
    expect([up.axis, up.sign]).toEqual(["y", -1]);
  });

  it("decides sooner for a browser that asks, but not for a finger that trembles", () => {
    const finger = down();
    expect(finger.settle()).toBe(false);
    finger.move(101, 102, 16);
    expect(finger.settle()).toBe(false);
    finger.move(101, 105, 32);
    expect(finger.axis).toBeNull();
    expect(finger.settle()).toBe(true);
    expect([finger.axis, finger.sign, finger.dy]).toEqual(["y", 1, 0]);
    expect(finger.settle()).toBe(false);
    expect(finger.move(101, 130, 48)).toBe(false);
    expect(finger.dy).toBe(25);
  });

  it("gives a tie to the page", () => {
    const finger = down();
    finger.move(110, 110, 16);
    expect(finger.axis).toBe("y");
  });

  it("keeps its way, and does not count what decided it", () => {
    const finger = down();
    finger.move(112, 100, 16);
    expect(finger.dx).toBe(0);
    expect(finger.move(130, 190, 32)).toBe(false);
    expect(finger.axis).toBe("x");
    expect([finger.dx, finger.dy]).toEqual([18, 90]);
  });

  it("is as quick as its last 100 ms", () => {
    const finger = down();
    finger.move(110, 100, 10);
    finger.move(111, 100, 300);
    finger.move(131, 100, 340);
    finger.move(151, 100, 380);
    expect(finger.speed("x", 380)).toBeCloseTo(40 / 80);
  });

  it("is not quick once it has rested", () => {
    const finger = down();
    finger.move(120, 100, 16);
    finger.move(180, 100, 48);
    expect(finger.speed("x", 48)).toBeGreaterThan(1);
    expect(finger.speed("x", 400)).toBe(0);
  });
});

describe("what a move does", () => {
  const tab = { lone: false, onTab: true };
  const page = { lone: false, onTab: false };
  const lone = { lone: true, onTab: true };

  it("skips, opens the player and brings the bottom back from the small player", () => {
    expect(meaning("small", "x", 1, tab)).toBe("skip");
    expect(meaning("small", "x", -1, lone)).toBe("skip");
    expect(meaning("small", "y", -1, tab)).toBe("player");
    expect(meaning("small", "y", -1, lone)).toBe("player");
    expect(meaning("small", "y", 1, lone)).toBe("bottom");
    expect(meaning("small", "y", 1, tab)).toBeNull();
  });

  it("closes the player downwards and opens the queue upwards", () => {
    expect(meaning("cover", "y", 1, tab)).toBe("player");
    expect(meaning("cover", "y", -1, tab)).toBe("panel");
    expect(meaning("cover", "x", 1, tab)).toBe("skip");
    expect(meaning("seek", "y", 1, tab)).toBe("player");
    expect(meaning("seek", "y", -1, tab)).toBeNull();
    expect(meaning("seek", "x", 1, tab)).toBeNull();
    expect(meaning("next", "y", -1, tab)).toBe("panel");
    expect(meaning("next", "x", 1, tab)).toBeNull();
    expect(meaning("parked", "y", 1, tab)).toBe("panel");
    expect(meaning("parked", "y", -1, tab)).toBeNull();
  });

  it("gives a song pulled right to the song, and the rest to the page", () => {
    expect(meaning("song", "x", 1, tab)).toBe("add");
    expect(meaning("song", "x", -1, tab)).toBe("tab");
    expect(meaning("page", "x", 1, tab)).toBe("tab");
    expect(meaning("search", "x", -1, tab)).toBe("source");
  });

  it("goes between the queue and the lyrics in them, and to another song over them", () => {
    for (const sign of [1, -1] as const) {
      expect(meaning("list", "x", sign, tab)).toBe("pane");
      expect(meaning("listTop", "x", sign, tab)).toBe("pane");
      expect(meaning("listKeys", "x", sign, tab)).toBe("pane");
      expect(meaning("parked", "x", sign, tab)).toBe("skip");
    }
    expect(meaning("listKeys", "y", 1, tab)).toBe("panel");
    expect(meaning("listKeys", "y", -1, tab)).toBeNull();
  });

  it("takes the queue down from its top, and scrolls it everywhere else", () => {
    expect(meaning("listTop", "y", 1, tab)).toBe("panel");
    expect(meaning("listTop", "y", -1, tab)).toBeNull();
    expect(meaning("list", "y", 1, tab)).toBeNull();
  });

  it("changes tabs on the tabs' own pages only", () => {
    expect(meaning("page", "x", 1, page)).toBeNull();
    expect(meaning("song", "x", -1, page)).toBeNull();
    expect(meaning("song", "x", 1, page)).toBe("add");
  });

  it("leaves up and down to the page", () => {
    for (const zone of ["search", "list", "song", "page"] as const) {
      expect(meaning(zone, "y", 1, lone)).toBeNull();
      expect(meaning(zone, "y", -1, lone)).toBeNull();
    }
  });
});

describe("how far a swipe has to be", () => {
  const rules: [string, SwipeRule][] = [...Object.entries(SWIPES), ["tab", tabRule(385)]];

  it.each(rules)("%s: just over goes through, just under does not", (_name, rule) => {
    const left = rule.farLeft ?? rule.far;
    expect(swiped(rule, rule.far + 0.5, 0)).toBe(1);
    expect(swiped(rule, rule.far - 0.5, 0)).toBe(0);
    expect(swiped(rule, -left - 0.5, 0)).toBe(-1);
    expect(swiped(rule, -left + 0.5, 0)).toBe(0);
  });

  it.each(rules)("%s: a quick one goes through earlier, but not at once", (_name, rule) => {
    const quick = rule.quick + 0.01;
    expect(swiped(rule, rule.least + 0.5, quick)).toBe(1);
    expect(swiped(rule, -rule.least - 0.5, -quick)).toBe(-1);
    expect(swiped(rule, rule.least - 0.5, quick)).toBe(0);
    expect(swiped(rule, rule.least + 0.5, rule.quick - 0.01)).toBe(rule.least + 0.5 >= rule.far ? 1 : 0);
  });

  it.each(rules)("%s: a quick move back takes it back", (_name, rule) => {
    expect(swiped(rule, 400, -rule.quick)).toBe(0);
    expect(swiped(rule, -400, rule.quick)).toBe(0);
  });

  it("needs less of the cover that stays towards the edge", () => {
    expect(swiped(SWIPES.lone, 14, 0)).toBe(1);
    expect(swiped(SWIPES.lone, -14, 0)).toBe(0);
  });

  it("goes nowhere without travel", () => {
    expect(swiped(SWIPES.small, 0, 3)).toBe(0);
  });
});

describe("the player and the bottom", () => {
  it("opens from half way, or by its speed", () => {
    expect(endsOpen(0.51, 0)).toBe(true);
    expect(endsOpen(0.5, 0)).toBe(false);
    expect(endsOpen(0.1, -0.35)).toBe(true);
    expect(endsOpen(0.9, 0.35)).toBe(false);
    expect(endsOpen(0.9, 0.34)).toBe(true);
  });

  it("comes back when the cover is pulled down", () => {
    expect(bottomReturns(13, 0)).toBe(false);
    expect(bottomReturns(14, 0)).toBe(true);
    expect(bottomReturns(4, 0.3)).toBe(true);
  });

  it("makes room with the scroll, all of it after 120 px", () => {
    expect(bottomAfterScroll(0, 60, 500, 4000)).toBe(0.5);
    expect(bottomAfterScroll(0.5, 90, 600, 4000)).toBe(1);
    expect(bottomAfterScroll(1, -30, 600, 4000)).toBe(0.75);
  });

  it("is all there at the top and on a short page", () => {
    expect(bottomAfterScroll(1, 1, 11, 4000)).toBe(0);
    expect(bottomAfterScroll(0, 100, 100, 139)).toBe(0);
  });

  it("stays as it is at the end, until the page goes up again", () => {
    expect(bottomAfterScroll(1, 5, 4000, 4000)).toBe(1);
    expect(bottomAfterScroll(1, -30, 3970, 4000)).toBe(0.75);
  });

  it("settles the way it was going", () => {
    expect(bottomSettles(0.3, 4)).toBe(1);
    expect(bottomSettles(0.2, 4)).toBe(0);
    expect(bottomSettles(0.7, -4)).toBe(0);
    expect(bottomSettles(0.8, -4)).toBe(1);
  });
});
