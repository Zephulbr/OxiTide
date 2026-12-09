// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { glideMs, takeGhost } from "./navMotion";

describe("the sidebar's motion", () => {
  it("glides names for 180 ms, plus a quarter of a ms per pixel up to 140 ms more", () => {
    expect(glideMs(0)).toBe(180);
    expect(glideMs(200)).toBe(230);
    expect(glideMs(-200)).toBe(230);
    expect(glideMs(5000)).toBe(320);
  });

  it("copies what leaves as an inert, unnamed ghost", () => {
    const pages = document.createElement("div");
    pages.id = "source-pages-tidal";
    pages.innerHTML = `<button id="inner">Albums</button>`;
    document.body.append(pages);
    const ghost = takeGhost(pages, null);
    expect(ghost).not.toBeNull();
    expect(ghost?.node.id).toBe("");
    expect(ghost?.node.querySelector("[id]")).toBeNull();
    expect(ghost?.node.getAttribute("aria-hidden")).toBe("true");
    expect(ghost?.node.inert).toBe(true);
    expect(ghost?.node.textContent).toBe("Albums");
    pages.remove();
  });
});
