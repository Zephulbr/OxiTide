// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Flights, tapped } from "./coverFlight";

/// The tapped cover becomes the page's and goes back. jsdom draws nothing: what is tested is what moves, from where
/// to where, and that nothing is left behind.

interface Moved {
  what: Element;
  frames: Record<string, unknown>[];
  flight: { onfinish: (() => void) | null };
}
let moved: Moved[];
let boxes: Map<string, DOMRect>;
let still: boolean;

beforeEach(() => {
  moved = [];
  still = false;
  boxes = new Map([
    ["art", new DOMRect(16, 300, 160, 160)],
    ["jacket", new DOMRect(92, 40, 200, 200)],
  ]);
  document.body.innerHTML = `
    <main>
      <div id="tab"><a href="#/album/5"><span class="art"><img src="/cover.jpg" alt=""></span><span class="title"> Loud </span></a></div>
      <div id="page"><header><div><div class="jacket" data-cover><img src="/large.jpg" alt=""></div></div><h1>Loud</h1></header><p>Songs</p></div>
    </main>`;
  vi.stubGlobal("matchMedia", () => ({ matches: still }));
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    return boxes.get(this.classList[0]) ?? new DOMRect();
  });
  Element.prototype.animate = function (this: Element, frames: never) {
    const flight = { onfinish: null };
    moved.push({ what: this, frames, flight });
    return flight as never;
  };
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  delete (Element.prototype as Partial<Element>).animate;
});

const el = (selector: string) => document.querySelector<HTMLElement>(selector)!;
const opened = () => {
  const flights = new Flights();
  flights.open("k", tapped(el("#tab .title"))!);
  return flights;
};

describe("a tapped link", () => {
  it("says what its page can show until the PC has answered", () => {
    expect(opened().seed("k")).toEqual({ title: "Loud", image: "/cover.jpg" });
    expect(tapped(el("#page p"))).toBeNull();
    el("#tab a").innerHTML = "Loud";
    expect(tapped(el("#tab a"))?.seed).toBeNull();
  });

  it("is forgotten with its page", () => {
    const flights = opened();
    flights.keep(["k"]);
    expect(flights.link("k")).toBe(el("#tab a"));
    flights.keep([]);
    expect([flights.link("k"), flights.seed("k")]).toEqual([null, null]);
  });
});

describe("the cover", () => {
  it("comes from where it was tapped, and the rest of the page rises", () => {
    opened().arrive("k", el("#page"));
    const [cover, ...rest] = moved;
    expect(cover.what).toBe(el(".jacket"));
    expect(cover.frames[0].transform).toBe("translate(-76.0px, 260.0px) scale(0.8000)");
    expect(rest.map((it) => it.what.tagName)).toEqual(["H1", "P"]);
  });

  it("just rises with its page when the tapped one is not to be seen, or there was none", () => {
    const flights = opened();
    boxes.set("art", new DOMRect(16, 900, 160, 160));
    flights.open("far", tapped(el("#tab a"))!);
    for (const key of ["far", "typed"]) {
      moved = [];
      flights.arrive(key, el("#page"));
      expect(moved.map((it) => it.what.id)).toEqual(["page"]);
    }
  });

  it("goes back to its place, and leaves nothing behind", () => {
    const flights = opened();
    const leaving = flights.leave("k", el("#page"));
    el("#page").remove();
    flights.back(el("#tab"), leaving);
    const flying = el("main > .jacket");
    expect(flying.style.left).toBe("16px");
    expect(moved.map((it) => it.what)).toEqual([el("#tab"), flying]);
    // One cover, not two.
    expect(el("#tab .art").style.visibility).toBe("hidden");
    moved[1].flight.onfinish?.();
    expect([el("#tab .art").style.visibility, document.querySelector("main > .jacket")]).toEqual(["", null]);
  });

  it("finds its place in a list that was made anew meanwhile", () => {
    const flights = opened();
    const leaving = flights.leave("k", el("#page"));
    el("#tab").innerHTML = String(el("#tab").innerHTML);
    flights.back(el("#tab"), leaving);
    expect(el("#tab .art").style.visibility).toBe("hidden");
  });

  it("lands at once when the next page opens", () => {
    const flights = opened();
    flights.back(el("#tab"), flights.leave("k", el("#page")));
    flights.arrive("k", el("#page"));
    expect([el("#tab .art").style.visibility, document.querySelector("main > .jacket")]).toEqual(["", null]);
  });

  it("stays put on a phone set to less motion", () => {
    still = true;
    const flights = opened();
    flights.arrive("k", el("#page"));
    flights.back(el("#tab"), flights.leave("k", el("#page")));
    expect(moved).toEqual([]);
  });
});
