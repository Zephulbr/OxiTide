// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { linkIn } from "./links";

afterEach(() => document.body.replaceChildren());

function click(html: string, init: MouseEventInit = {}, own?: (event: Event) => void) {
  document.body.innerHTML = html;
  const at = document.querySelector(".at")!;
  if (own) at.addEventListener("click", own);
  let found: string | null | undefined;
  const listen = (event: MouseEvent) => {
    found = linkIn(event);
    // jsdom would follow it.
    event.preventDefault();
  };
  window.addEventListener("click", listen, { once: true });
  at.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, ...init }));
  return found;
}

describe("a tap on a link of the phone page", () => {
  it("names its address, wherever in the link it lands", () => {
    expect(click(`<a href="#/album/1"><b class="at">Loud</b></a>`)).toBe("#/album/1");
  });

  it("is the browser's when it leads elsewhere, opens a new tab, or a key is held", () => {
    expect(click(`<a class="at" href="https://tidal.com/magazine">Read</a>`)).toBeNull();
    expect(click(`<a class="at" href="#/album/1" target="_blank">Loud</a>`)).toBeNull();
    expect(click(`<a class="at" href="#/album/1">Loud</a>`, { ctrlKey: true })).toBeNull();
    expect(click(`<button class="at">Loud</button>`)).toBeNull();
  });

  it("is left alone when the link answered by itself", () => {
    expect(click(`<a class="at" href="#/home">Home</a>`, {}, (event) => event.preventDefault())).toBeNull();
  });
});
