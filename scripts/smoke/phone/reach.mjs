// Goes through the built phone page with keys, as a keyboard and a screen reader do, against the stand-in PC (pc.mjs),
// and looks at it as phones set up for that show it (2026-12-31-oxitide-phone-remote-2-design.md, RM2-D31 and D32).
//
//   npm --prefix ui run build
//   node scripts/smoke/phone/reach.mjs [--browser chromium|firefox] [--width 385] [--part stops|keys|looks]
//
//   stops  Tab through every kind of page, the player and what is in it: each stop has a name and a ring, and nothing
//          lies over it
//   keys   Enter, Escape and the arrows do what fingers do, and the focus goes into what opens and back to what opened
//          it; a finger's focus has no ring
//   looks  less motion, texts twice as large, and a contrast theme (Chromium only)
//
// Exit code 0 when every check holds. What a screen reader says of it, only a phone tells.

import { mkdtemp, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { find, launch } from "./browsers.mjs";
import { createPc } from "./pc.mjs";

const args = process.argv.slice(2);
const option = (name) => (args.includes(name) ? args[args.indexOf(name) + 1] : null);
const SCREENS = [[320, 568], [385, 734]].filter(([w]) => !option("--width") || w === Number(option("--width")));
const PARTS = ["stops", "keys", "looks"].filter((name) => !option("--part") || name === option("--part"));
const BROWSERS = ["chromium", "firefox"].filter((name) => !option("--browser") || name === option("--browser")).filter(find);

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/// Runs in the page: what has the focus. `on` is how many of five points of it are its own on the screen.
const STOP = `(() => {
  const el = document.activeElement;
  if (!el || el === document.body || el === document.documentElement) return null;
  const r = el.getBoundingClientRect(), s = getComputedStyle(el);
  const by = el.getAttribute("aria-labelledby");
  const name = el.getAttribute("aria-label") ?? (by && document.getElementById(by)?.textContent) ?? (el.textContent.trim() || el.placeholder || "");
  // A search box shows it on the glass round it.
  const ringed = s.outlineStyle !== "none" && parseFloat(s.outlineWidth) > 0 || (el.matches("input") && !!el.closest(".glass, .well"));
  const on = [[.5, .5], [.2, .5], [.8, .5], [.5, .2], [.5, .8]].filter(([x, y]) => {
    const hit = document.elementFromPoint(r.x + r.width * x, r.y + r.height * y);
    return hit && (hit === el || el.contains(hit) || hit.contains(el));
  }).length;
  // After the last one the browser's own bars are next, and Firefox keeps the focus there.
  const all = [...document.querySelectorAll("a[href], button, input, [tabindex='0']")].filter((one) => one.tabIndex >= 0 && !one.disabled && !one.closest("[inert]") && one.checkVisibility({ visibilityProperty: true }));
  window.__stops ??= new Map();
  if (!window.__stops.has(el)) window.__stops.set(el, window.__stops.size);
  return { id: window.__stops.get(el), last: el === all.at(-1), name: name.replace(/\\s+/g, " ").slice(0, 60), ring: ringed && el.matches(":focus-visible"), on,
    dead: !!el.closest("[inert], [aria-hidden=true]") || s.visibility !== "visible", what: el.tagName.toLowerCase() + "." + [...el.classList].filter((c) => !c.startsWith("svelte")).join("."), at: [r.x, r.y, r.width, r.height].map(Math.round) };
})()`;

/// Runs in the page: every text twice as large, as a phone's own text size makes it.
const LARGE = `(() => {
  const walk = (rules) => {
    for (const rule of rules) {
      const size = rule.style?.fontSize;
      if (size && /px|var\\(/.test(size)) rule.style.setProperty("font-size", "calc(2 * (" + size + "))", rule.style.getPropertyPriority("font-size"));
      if (rule.cssRules) walk(rule.cssRules);
    }
  };
  for (const sheet of document.styleSheets) walk(sheet.cssRules);
  dispatchEvent(new Event("resize"));
  return getComputedStyle(document.documentElement).getPropertyValue("--large").trim();
})()`;

async function run(part, browser, width, height, dir) {
  const pc = createPc({ local: true });
  const url = `http://127.0.0.1:${await pc.listen()}/remote`;
  const name = `${browser} ${width} ${part}`;
  const failed = [];
  let held = 0;
  const check = (what, holds, seen) => {
    if (holds) held += 1;
    else failed.push(`${name}: ${what}${seen === undefined ? "" : ` (${JSON.stringify(seen)})`}`);
  };
  let page;
  let opened = 0;
  /// The page anew, so that the first Tab starts at its top in both browsers.
  const goto = async (hash, ready = "main .sheet.top :is(a, [data-song])") => {
    await page.goto(`${url}?${(opened += 1)}${hash}`);
    await until(`document.querySelector(${JSON.stringify(ready)}) && document.querySelector(".small .words")`, 8000);
    await sleep(900);
    // The tip about the volume comes once, and lies over things for a while.
    await page.eval(`localStorage.setItem("oxi.volumeTurn", "1")`);
  };
  /// Waits until `code` holds in the page, and returns what it came to either way.
  const until = async (code, ms = 2500) => {
    let seen;
    for (const end = Date.now() + ms; ; await sleep(40)) {
      seen = await page.eval(`(() => { try { return ${code}; } catch { return null; } })()`).catch(() => null);
      if (seen || Date.now() > end) return seen;
    }
  };
  const focus = (selector, i = 0) =>
    page.eval(`(() => { const el = document.querySelectorAll(${JSON.stringify(selector)})[${i}]; el.focus({ focusVisible: true }); return document.activeElement === el; })()`);
  const at = (selector, i = 0) =>
    page.eval(`(() => { const r = document.querySelectorAll(${JSON.stringify(selector)})[${i}].getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
  const has = (selector) => until(`document.activeElement.matches(${JSON.stringify(selector)})`);
  const asked = (method) => pc.calls.filter((call) => call.method === method).length;
  const again = async (method, was) => {
    for (const end = Date.now() + 2000; asked(method) <= was && Date.now() < end; ) await sleep(30);
    await sleep(100);
    return asked(method) > was;
  };

  async function stops() {
    page = await launch(browser, dir, { width, height, still: true });
    const walk = async (screen, least) => {
      const seen = new Set();
      const wrong = [];
      for (let i = 0; i < 26; i += 1) {
        await page.key("Tab");
        await sleep(20);
        const stop = await page.eval(STOP);
        // Out into the browser's own bars, or round.
        if (!stop || seen.has(stop.id)) break;
        seen.add(stop.id);
        const bad = [!stop.name && "no name", !stop.ring && "no ring", stop.dead && "not there", !stop.on && "covered"].filter(Boolean);
        if (bad.length) wrong.push(`${bad.join(", ")}: ${stop.what} “${stop.name}” ${stop.at}`);
        if (stop.last) break;
      }
      check(`every stop on ${screen} has a name and a ring, and can be seen`, wrong.length === 0, wrong.slice(0, 3));
      check(`and there are stops on ${screen}`, seen.size >= least, seen.size);
    };
    for (const [screen, hash] of [
      ["Home", "#/home"], ["Explore", "#/explore"], ["the Library", "#/library"], ["a list of songs", "#/local/tracks"], ["an album", "#/album/104"],
      ["a playlist", "#/playlist/made-up-0"], ["an artist", "#/artist/4"],
    ]) {
      await goto(hash);
      await walk(screen, 12);
    }
    const enter = async (selector, ready, i = 0) => {
      await focus(selector, i);
      await page.key("Enter");
      await until(ready);
      await sleep(150);
    };
    await enter(".small .words", `document.activeElement.closest(".player header")`);
    await walk("the player", 12);
    await enter(".player .next", `document.activeElement.closest(".player .seg")`);
    await walk("the queue", 12);
    await enter(".player .seg button", `document.querySelector(".lyrics")`, 1);
    await walk("the lyrics", 5);
    check("the lyrics no longer follow the song while keys go through them", await page.eval(`!!document.querySelector(".player .follow")`));
    await enter(".player header .icon-btn", `document.querySelector("[role=dialog]")`, 1);
    await walk("a sheet", 4);
  }

  async function keys() {
    page = await launch(browser, dir, { width, height });
    await goto("#/home");
    const enter = async (selector, i = 0) => {
      check(`${selector} can have the focus`, await focus(selector, i));
      await page.key("Enter");
    };
    const ring = async (what) => {
      const stop = await page.eval(STOP);
      check(`${what}, and shows it`, stop?.ring && !stop.dead, stop);
    };

    /* ---- Into the player and what is in it, and back ---- */
    await enter(".small .words");
    check("the player takes the focus", await has(".player header .icon-btn"));
    await ring("its first key has it");
    for (const [selector, i, what] of [[".player header .where", 0, "where it plays"], [".player header .icon-btn", 1, "its menu"], [".player .moon", 0, "the sleep timer"]]) {
      await enter(selector, i);
      check(`${what} takes the focus`, await until(`document.activeElement.closest("[role=dialog]")`) !== null);
      await sleep(300);
      await page.key("Escape");
      check(`and gives it back`, await has(selector), await page.eval(STOP));
      await ring("the key that opened it has it again");
    }
    for (const [selector, word] of [[".player .next", "Queue"], [".player .foot .words", "Lyrics"]]) {
      await enter(selector);
      check(`${word} takes the focus`, await until(`document.activeElement.matches(".player .seg [aria-pressed=true]") && document.activeElement.textContent === "${word}"`));
      if (word === "Queue") {
        await enter(".player .tools .icon-btn");
        await until(`document.activeElement.closest("[role=dialog]")`);
        await sleep(300);
        await page.key("Escape");
        check("a sheet over the queue gives it back to the queue", await has(".player .tools .icon-btn"));
      }
      await page.key("Escape");
      check(`and gives it back`, await has(selector), await page.eval(STOP));
    }

    /* ---- The arrows ---- */
    let was = asked("set_volume");
    const loud = pc.state().volume;
    check("the cover can have the focus", await focus(".player .turner"));
    await page.key("ArrowDown");
    check("an arrow down on the cover is quieter", (await again("set_volume", was)) && pc.state().volume < loud, [loud, pc.state().volume]);
    was = asked("seek");
    check("the seek line can have the focus", await focus(".player [role=slider]:not(.turner)"));
    await page.key("ArrowRight");
    check("an arrow on the seek line seeks", await again("seek", was));
    await focus(".player header .icon-btn");
    await page.key("Escape");
    check("Escape closes the player, and the small one has the focus again", await has(".small .words"), await page.eval(STOP));

    /* ---- Pages ---- */
    await sleep(500);
    await enter('main .sheet.top a[href^="#/album"]');
    check("a page that opens has the focus on Back", await has("main .sheet.top .back"), await page.eval(STOP));
    await sleep(500);
    await page.key("Escape");
    check("and gives it back to its tile", await has('a[href^="#/album"]'), await page.eval(STOP));
    await sleep(500);
    await enter(".small .words");
    await has(".player header .icon-btn");
    await enter(".player .titles a", 1);
    check("a link in the player opens its page, with the focus on Back", await has("main .sheet.top .back"), await page.eval(STOP));
    await goto("#/playlist/made-up-0");
    await enter(".keys .field button");
    check("a list's search has the focus once it is open", await has(".keys .field input"));
    await page.key("Escape");
    check("and gives it back to its key", await has(".keys .field button"), await page.eval(STOP));

    /* ---- The bottom comes back for it ---- */
    await page.eval("(scrollTo(0, 500), 1)");
    check("the tabs are away once the page has scrolled", await until(`getComputedStyle(document.querySelector(".tabs")).visibility === "hidden" || Number(getComputedStyle(document.querySelector(".tabs")).opacity) === 0`));
    await focus(".small .words");
    check("and come back when the focus reaches the bottom", await until(`Number(getComputedStyle(document.querySelector(".tabs")).opacity) === 1 && getComputedStyle(document.querySelector(".tabs")).visibility === "visible"`));
    await enter(".tabs a", 1);
    check("Enter on a tab goes there", await until(`location.hash === "#/explore"`));

    /* ---- A finger has no ring ---- */
    await goto("#/home");
    await page.tap(await at(".small .words"));
    check("tapped open, the player has the focus too", await has(".player header .icon-btn"));
    check("but no ring", (await page.eval(STOP))?.ring === false);
    await sleep(300);
    await page.tap(await at(".player .next"));
    check("nor has the queue", (await has(".player .seg [aria-pressed=true]")) && (await page.eval(STOP))?.ring === false);
  }

  async function looks() {
    const cut = (selector, inside) =>
      page.eval(`[...document.querySelectorAll(${JSON.stringify(selector)})].filter((el) => el.offsetHeight > 0).map((el) => [el.querySelector(${JSON.stringify(inside)})?.scrollHeight ?? 0, el.clientHeight]).filter(([text, room]) => text > room + 1)`);
    const rgb = (selector, what) => page.eval(`getComputedStyle(document.querySelector(${JSON.stringify(selector)})).${what}`);

    /* ---- Less motion ---- */
    page = await launch(browser, dir, { width, height, still: true });
    await goto("#/home");
    const steps = await page.eval(`(async () => { const seen = new Set(); scrollTo(0, 400); for (let i = 0; i < 24; i += 1) { await new Promise(requestAnimationFrame); seen.add(Math.round(document.querySelector(".small > .cover").getBoundingClientRect().width)); } return [...seen]; })()`);
    check("with less motion the bottom goes in one step", steps.every((w) => w === 76 || w === 56) && steps.includes(56), steps);
    const quick = await page.eval(`(async () => { document.querySelector(".small .words").click(); for (let i = 0; i < 4; i += 1) await new Promise(requestAnimationFrame); const pane = getComputedStyle(document.querySelector(".player .pane")); return [pane.visibility, pane.clipPath]; })()`);
    check("and the player is there at once", quick.join() === "visible,none", quick);
    const turns = await page.eval(`(async () => { const record = document.querySelector(".fly .record"); const at = () => getComputedStyle(record).rotate + getComputedStyle(record).transform; const was = at(); await new Promise((r) => setTimeout(r, 500)); return [was, at()]; })()`);
    check("where the record does not turn", turns[0] === turns[1] && pc.state().playing, turns);

    /* ---- Texts twice as large ---- */
    await goto("#/home");
    check("the page notices that texts are twice as large", (await page.eval(LARGE)) === "1.00");
    await sleep(400);
    for (const hash of ["#/home", "#/explore", "#/library", "#/local/tracks", "#/album/104", "#/artist/4"]) {
      await page.eval(`(location.hash = "${hash}", 1)`);
      await until(`document.querySelector("main .sheet.top :is(a, [data-song])")`);
      await sleep(500);
      check(`${hash} is no wider than the screen with them`, (await page.eval("document.documentElement.scrollWidth - innerWidth")) <= 0);
      const rows = await cut("main .sheet.top [data-song] .in", ".text");
      check(`and its songs do not run into each other`, rows.length === 0, rows.slice(0, 2));
      if (width < 360 || !["#/explore", "#/library"].includes(hash)) continue;
      const words = await page.eval(`[...document.querySelectorAll("${hash === "#/explore" ? ".search .strip .on .word" : ".keys .source .ellipsis"}")].filter((el) => el.scrollWidth > el.clientWidth + 1).map((el) => el.textContent)`);
      check("and the source's name is whole", words.length === 0, words);
    }
    check("the small player holds its two lines", (await page.eval(`(() => { const words = document.querySelector(".small .words"); return words.scrollHeight - words.clientHeight; })()`)) <= 1);
    await focus(".small .words");
    await page.key("Enter");
    await until(`document.activeElement.closest(".player header")`);
    check("the player's top holds what it says", (await cut(".player header", ".where")).length === 0, await cut(".player header", ".where"));
    check("so does the key to the queue", (await cut(".player .next", ".text")).length === 0);
    const low = await page.eval(`(() => { const face = document.querySelector(".player .face"); return [face.scrollHeight - face.clientHeight, getComputedStyle(face).overflowY]; })()`);
    check("and what the screen does not hold can be scrolled to", low[0] <= 1 || low[1] === "auto", low);
    await focus(".player .next");
    await page.key("Enter");
    await until(`document.activeElement.closest(".player .seg")`);
    check("the queue's songs do not run into each other", (await cut(".player .list .row", ".text")).length === 0, (await cut(".player .list .row", ".text")).slice(0, 2));
    check("and the song over it has room", (await cut(".player .parked", ".text")).length === 0);
    const end = await page.eval(`(async () => { const list = document.querySelector(".player .scroller"); list.scrollTo(0, 1e6); await new Promise((r) => setTimeout(r, 300)); const keys = [...document.querySelectorAll(".player .low > *")].map((el) => el.getBoundingClientRect()); return [Math.max(...[...list.querySelectorAll(".row")].map((row) => row.getBoundingClientRect().bottom)), Math.min(...keys.map((r) => r.top)), Math.min(...keys.map((r) => r.left)), Math.max(...keys.map((r) => r.right))]; })()`);
    check("its last song comes free of the keys", end[0] <= end[1] + 8, end);
    check("which all are on the screen", end[2] >= 0 && end[3] <= width, end);
    await page.eval(`[...document.querySelectorAll(".player .list .row > .icon-btn")].at(-1).click()`);
    const said = await until(`document.querySelector(".toast button") && document.querySelector(".toast").getBoundingClientRect().bottom`);
    check("and the message with Undo is over them", said && said <= end[1], [said, end[1]]);

    /* ---- A contrast theme ---- */
    if (browser !== "chromium") return;
    if (page.log.length) check("nothing went wrong", false, page.log.slice(0, 3));
    await page.close();
    page = await launch(browser, dir, { width, height, still: true, contrast: true });
    await goto("#/explore");
    const glass = await page.eval(`[...document.querySelectorAll(".glass")].map((el) => { const s = getComputedStyle(el); return [el.className.replace(/svelte-\\w+/g, "").trim(), s.backgroundColor, s.borderTopColor]; }).filter(([, fill, edge]) => fill.startsWith("rgba") || edge === fill)`);
    check("in a contrast theme nothing shows through the glass, and it has an edge", glass.length === 0, glass);
    check("no picture lies under the page", (await rgb(".backdrop > *", "display")) === "none");
    const frames = await page.eval(`[...document.querySelectorAll(".plate")].map((el) => getComputedStyle(el).borderTopWidth)`);
    check("what is chosen has a frame", frames.length > 1 && frames.every((w) => w === "2px"), frames);
    await goto("#/home");
    check("the chosen chip shows its word", (await rgb(".chips > .primary", "forcedColorAdjust")) === "none" && (await rgb(".chips > .primary", "color")) !== (await rgb(".chips > .primary", "backgroundColor")));
    check("and the others have an edge", (await rgb(".chips > :not(.primary)", "outlineStyle")) === "solid");
  }

  const timer = setTimeout(() => void page?.close().catch(() => {}), 120_000);
  try {
    await { stops, keys, looks }[part]();
    check("nothing went wrong in the page", page.log.length === 0, page.log.slice(0, 3));
  } catch (e) {
    failed.push(`${name}: stopped: ${e.stack ?? e}`);
  } finally {
    clearTimeout(timer);
    await page?.close().catch(() => {});
    pc.close();
  }
  console.log(`${name}: ${held} hold, ${failed.length} do not`);
  return failed;
}

const dir = await mkdtemp(path.join(os.tmpdir(), "oxitide-phone-"));
const jobs = BROWSERS.flatMap((name) => PARTS.flatMap((part) => SCREENS.map(([w, h]) => [part, name, w, h])));
if (jobs.length === 0) {
  console.error("Nothing to do: no such browser here, or no such part or width.");
  process.exit(1);
}
const wrong = [];
const next = async () => {
  for (let job = jobs.shift(); job; job = jobs.shift()) wrong.push(...(await run(...job, dir)));
};
await Promise.all([next(), next(), next(), next()]);
await rm(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 }).catch(() => {});
for (const line of wrong.sort()) console.log(`  ${line}`);
process.exit(wrong.length ? 1 : 0);
