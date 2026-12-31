// Drives the built phone page with a finger, in Chromium and Firefox, against the stand-in PC (pc.mjs), and compares
// it with the measures of the spec (2026-12-31-oxitide-phone-remote-2-design.md, §5).
//
//   npm --prefix ui run build
//   node scripts/smoke/phone/check.mjs [--browser chromium|firefox] [--width 385] [--shots <dir>]
//
// Exit code 0 when every check holds. A headless browser has no address bar, no keyboard and no edge of the screen
// that means Back: those, and how smooth it is, only a phone can show. A finger made by Firefox's test interface
// scrolls the document but no box inside it (a bare page with one box shows the same), so that check is left out there.
// Its pictures (--shots) are also drawn without the blur behind the glass.

import { existsSync } from "node:fs";
import { mkdir, mkdtemp, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { find, launch } from "./browsers.mjs";
import { createPc } from "./pc.mjs";

const args = process.argv.slice(2);
const option = (name) => (args.includes(name) ? args[args.indexOf(name) + 1] : null);
const shots = option("--shots");
/// The smallest phone still sold, a common small one, the owner's, a large one. The heights are with the address bar.
const SCREENS = [[320, 568], [360, 640], [385, 734], [412, 800]].filter(([w]) => !option("--width") || w === Number(option("--width")));
const BROWSERS = ["chromium", "firefox"].filter((name) => !option("--browser") || name === option("--browser"));

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/// Runs in the page: what the checks look at.
const LOOK = `(() => {
  const box = (selector) => {
    const el = document.querySelector(selector);
    if (!el) return null;
    const r = el.getBoundingClientRect(), s = getComputedStyle(el);
    return { x: r.x, y: r.y, w: r.width, h: r.height, right: innerWidth - r.right, below: innerHeight - r.bottom,
      seen: s.visibility !== "hidden" && s.display !== "none" ? Number(s.opacity) : 0 };
  };
  const player = document.querySelector("section.player");
  const face = document.querySelector(".player .face > *");
  const list = document.querySelector(".player .scroller");
  return {
    hash: location.hash, y: scrollY, room: document.documentElement.scrollHeight - innerHeight,
    wide: document.documentElement.scrollWidth - innerWidth,
    tab: document.querySelector(".tabs a[aria-current]")?.getAttribute("href"),
    pill: box(".tabs"), plate: box(".tabs .plate"), cover: box(".small > .cover"), glass: box(".small > .glass"),
    words: box(".small .words"), play: box(".small .play"), skip: box(".small .play + .key"),
    title: document.querySelector(".small .words b")?.textContent,
    ring: box(".small .ring"),
    open: !!player && !player.inert && getComputedStyle(player).visibility === "visible" && getComputedStyle(player).clipPath === "none",
    shut: !!player && player.inert && getComputedStyle(player).visibility === "hidden",
    over: face ? face.scrollHeight - face.clientHeight : null,
    list: list ? list.scrollTop : null,
    page: document.querySelector("main .sheet.top h1")?.textContent ?? null,
    message: box(".toast"), keys: box(".player .transport"),
  };
})()`;

async function run(browser, width, height, dir) {
  const pc = createPc();
  const port = await pc.listen();
  const page = await launch(browser, dir, { width, height });
  const failed = [];
  let held = 0;
  const name = `${browser} ${width}`;
  const check = (what, holds, seen) => {
    if (holds) held += 1;
    else failed.push(`${name}: ${what}${seen === undefined ? "" : ` (${JSON.stringify(seen)})`}`);
  };
  const near = (a, b, by = 1) => typeof a === "number" && Math.abs(a - b) <= by;
  const look = () => page.eval(LOOK);
  /// Waits until `is` holds of what the page shows, and returns that either way.
  const until = async (is, ms = 2500) => {
    let seen = await look();
    for (const end = Date.now() + ms; !is(seen) && Date.now() < end; seen = await look()) await sleep(50);
    return seen;
  };
  const shot = async (what) => {
    if (shots) await page.shot(path.join(shots, `${browser}-${width}-${what}.png`));
  };
  const middle = (box) => [box.x + box.w / 2, box.y + box.h / 2];
  const asked = (method) => pc.calls.filter((c) => c.method === method).length;
  /// Whether the PC was asked for `method` again since it had been `was` times, and has done it.
  const past = async (method, was) => {
    for (const end = Date.now() + 2000; asked(method) <= was && Date.now() < end; ) await sleep(30);
    await sleep(120);
    return asked(method) > was;
  };

  try {
    await page.goto(`http://127.0.0.1:${port}/remote`);
    // The glass slides out of the cover first.
    let now = await until((s) => near(s.glass?.right, 10, 0.2) && s.room > 800, 8000);
    await sleep(300);
    now = await look();
    await shot("home");

    /* ---- The bottom (RM2-D10, D11) ---- */
    check("nothing is wider than the screen on Home", now.wide <= 0, now.wide);
    check("the pill is 274 by 60, 10 from the bottom, in the middle", near(now.pill?.w, 274) && near(now.pill?.h, 60) && near(now.pill?.below, 10) && near(now.pill?.x, now.pill?.right), now.pill);
    check("the cover is 76, 10 from the left, 10 over the pill", near(now.cover?.w, 76) && near(now.cover?.x, 10) && near(now.pill.y - now.cover.y - now.cover.h, 10), now.cover);
    check("the glass is as high as the cover and ends 10 from the right", near(now.glass?.h, 76) && near(now.glass?.right, 10) && near(now.glass?.y, now.cover?.y), now.glass);
    check("the title has room", now.words?.w > 80, now.words?.w);
    check("the keys are level with the glass", near(middle(now.play)[1], middle(now.glass)[1]) && near(middle(now.skip)[1], middle(now.glass)[1]));
    check("the last key is as far from the edge as from above and below", near(now.glass.x + now.glass.w - now.skip.x - now.skip.w, (now.glass.h - now.skip.h) / 2, width < 340 ? 8 : 3), [now.glass.x + now.glass.w - now.skip.x - now.skip.w, (now.glass.h - now.skip.h) / 2]);

    /* ---- It makes room (RM2-D12), and the cover that stays skips (RM2-D13) ---- */
    const side = [width - 12, height * 0.55];
    await page.drag(side, [side[0], side[1] - 260], 260, 40);
    now = await until((s) => near(s.cover?.w, 56) && s.pill.seen === 0);
    await sleep(500);
    now = await look();
    await shot("away");
    check("scrolling down leaves the cover alone, 56, at the right, 26 from the edge", near(now.cover?.w, 56) && near(now.cover?.right, 26) && near(now.cover?.below, 15), now.cover);
    check("the ring goes round it", near(now.ring?.w, 66) && near(now.ring?.right, 21) && now.ring?.seen > 0.9, now.ring);
    check("the pill is gone", now.pill?.seen === 0, now.pill?.seen);
    let at = pc.state().currentIndex;
    let was = asked("next");
    await page.drag(middle(now.cover), [middle(now.cover)[0] + 26, middle(now.cover)[1]], 90);
    check("a swipe to the right on it is the next track", (await past("next", was)) && pc.state().currentIndex === at + 1, pc.state().currentIndex - at);
    await sleep(700);
    at = pc.state().currentIndex;
    was = asked("queue_jump");
    await page.drag(middle(now.cover), [middle(now.cover)[0] - 40, middle(now.cover)[1]], 120);
    check("a swipe to the left is the one before", (await past("queue_jump", was)) && pc.state().currentIndex === at - 1, pc.state().currentIndex - at);
    await sleep(700);
    await page.drag(middle(now.cover), [middle(now.cover)[0], Math.min(height - 1, middle(now.cover)[1] + 40)], 160, 120);
    now = await until((s) => s.pill?.seen > 0.99 && near(s.cover?.w, 76));
    check("pulled down, the rest comes back", now.pill?.seen > 0.99 && near(now.cover?.w, 76), [now.pill?.seen, now.cover?.w]);
    await page.drag(side, [side[0], side[1] - 260], 260, 40);
    now = await until((s) => s.pill?.seen === 0);
    await page.drag([side[0], height * 0.3], [side[0], height * 0.3 + 160], 200, 40);
    now = await until((s) => s.pill?.seen > 0.99);
    check("scrolling up brings it back too", now.pill?.seen > 0.99, now.pill?.seen);

    /* ---- Tab to tab (RM2-D6), each at its own place (RM2-D5) ---- */
    /// The page glides on after a finger left it.
    const rest = async () => {
      for (let was = -1, y = (await look()).y; y !== was; y = (await look()).y) {
        was = y;
        await sleep(200);
      }
    };
    await rest();
    // A row's title: nothing under it scrolls sideways.
    const title = await page.eval(`(() => {
      const one = document.querySelectorAll("main .sheet.top .section-title")[4];
      one.scrollIntoView({ block: "center", behavior: "instant" });
      const r = one.getBoundingClientRect();
      return r.top + r.height / 2;
    })()`);
    await rest();
    await sleep(400);
    const left = (await look()).y;
    check("Home is long enough to be left somewhere", left > 200, left);
    const from = [width * 0.8, title];
    await page.drag(from, [from[0] - 50, from[1] + 2], 260, 160);
    await sleep(500);
    now = await look();
    check("a short slow swipe does not change the tab", now.hash === "#/home" && near(now.y, left, 2), [now.hash, now.y]);
    await page.drag(from, [width * 0.25, from[1] + 4], 180, 0);
    now = await until((s) => s.hash === "#/explore" && near(s.plate?.x - s.pill?.x, 4 + 88, 2));
    check("a swipe to the left opens Explore, at its top", now.hash === "#/explore" && now.y === 0, [now.hash, now.y]);
    check("the plate went along", near(now.plate?.x - now.pill?.x, 4 + 88, 2), now.plate?.x - now.pill?.x);
    check("nothing is wider than the screen on Explore", now.wide <= 0, now.wide);
    await sleep(500);
    await shot("explore");
    // Genres are the first row there.
    const genres = await page.eval(`(() => { const r = document.querySelector("main .sheet.top .section-title").getBoundingClientRect(); return r.top + r.height / 2; })()`);
    await page.drag([width * 0.2, genres], [width * 0.8, genres + 3], 180, 0);
    now = await until((s) => s.hash === "#/home");
    await sleep(400);
    now = await look();
    check("back on Home it is where it was left", now.hash === "#/home" && near(now.y, left, 2), [now.y, left]);

    const tabs = await page.eval(`[...document.querySelectorAll(".tabs a")].map((a) => { const r = a.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2, r.width, r.height]; })`);
    check("every tab is at least 44 each way", tabs.every(([, , w, h]) => w >= 44 && h >= 44), tabs.map((t) => t.slice(2)));
    await page.tap(tabs[2].slice(0, 2));
    now = await until((s) => s.hash === "#/library");
    check("a tap on the pill opens Library", now.hash === "#/library", now.hash);
    check("nothing is wider than the screen on Library", now.wide <= 0, now.wide);
    await sleep(400);
    await shot("library");
    await page.tap(tabs[0].slice(0, 2));
    now = await until((s) => s.hash === "#/home" && near(s.y, left, 2));
    check("and Home again, at its place", now.hash === "#/home" && near(now.y, left, 2), [now.hash, now.y]);
    await sleep(500);

    /* ---- The small player's own swipes, and the player (RM2-D14, D16) ---- */
    now = await look();
    was = asked("next");
    const song = now.title;
    await page.drag(middle(now.words), [middle(now.words)[0] + 60, middle(now.words)[1]], 140);
    check("a swipe to the right on the glass is the next track", await past("next", was));
    now = await until((s) => s.title !== song, 1200);
    check("and its name is there", now.title !== song, now.title);
    await sleep(150);
    now = await look();
    await page.tap(middle(now.words));
    now = await until((s) => s.open);
    await sleep(300);
    now = await look();
    check("a tap opens the player", now.open);
    check("all of it fits", now.over !== null && now.over <= 1, now.over);
    check("nothing is wider than the screen in it", now.wide <= 0, now.wide);
    check("the first tip leaves the keys free", now.message && now.message.y + now.message.h < now.keys.y, [now.message, now.keys]);
    await shot("player");
    await page.eval("history.back()");
    now = await until((s) => s.shut);
    check("Back closes it, and the page is where it was", now.shut && near(now.y, left, 2), [now.shut, now.y, left]);
    await sleep(300);

    now = await look();
    const grip = middle(now.words);
    await page.drag(grip, [grip[0], grip[1] - height * 0.55], 320, 0);
    now = await until((s) => s.open);
    check("pulled up, the small player becomes the player", now.open);
    // By its header: up and down on the big cover is still the volume.
    await page.drag([width * 0.85, 28], [width * 0.85, 28 + height * 0.55], 320, 0);
    now = await until((s) => s.shut);
    check("pulled down, it goes back", now.shut);
    await sleep(300);

    // The player is pulled down from anywhere, but on the big cover up and down is the volume.
    const spot = (selector) => page.eval(`(() => { const r = document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
    for (const [what, selector] of [["title", ".player .titles"], ["times", ".player .times"], ["play key", ".player .transport .play"]]) {
      await page.tap(middle((await look()).words));
      await until((s) => s.open);
      await sleep(250);
      was = asked("play_pause");
      const start = await spot(selector);
      await page.drag(start, [start[0], Math.min(height - 4, start[1] + height * 0.3)], 160, 0);
      now = await until((s) => s.shut);
      check(`a finger down on the ${what} closes it`, now.shut);
      check("and presses nothing", asked("play_pause") === was);
      await sleep(300);
    }
    await page.tap(middle((await look()).words));
    await until((s) => s.open);
    await sleep(250);
    was = asked("set_volume");
    const big = await spot(".player .stage");
    await page.drag(big, [big[0], big[1] + 90], 200, 0);
    check("a finger down on the big cover is the volume", await past("set_volume", was));
    check("and leaves the player open", (await look()).open);
    await page.eval("history.back()");
    await until((s) => s.shut);
    await sleep(300);
    now = await look();
    await page.drag(middle(now.words), [middle(now.words)[0], middle(now.words)[1] - 50], 300, 200);
    await sleep(600);
    now = await look();
    check("a short slow pull does not open it", now.shut, now.shut);

    /* ---- The queue scrolls inside the player ---- */
    await page.tap(middle(now.words));
    await until((s) => s.open);
    await sleep(200);
    await page.tap(await page.eval(`(() => { const r = document.querySelectorAll(".player .seg button")[1].getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`));
    now = await until((s) => s.list !== null);
    await sleep(500);
    const top = (await look()).list;
    await shot("queue");
    await page.drag([width / 2, height * 0.75], [width / 2, height * 0.3], 240, 60);
    await sleep(500);
    now = await look();
    if (browser !== "firefox") check("the queue scrolls in its own box", now.list > top + 80, [top, now.list]);
    check("the page under it does not, and the player stays", near(now.y, left, 2) && now.open, [now.y, now.open]);
    await page.drag([width / 2, height * 0.35], [width / 2, height * 0.8], 240, 60);
    await sleep(500);
    check("a finger down on the queue does not take the player along", (await look()).open);
    await page.eval("history.back()");
    now = await until((s) => s.list === null);
    check("Back leads from the queue to the player", now.list === null && now.open, [now.list, now.open]);
    await page.eval("history.back()");
    await until((s) => s.shut);

    /* ---- A page over a tab (RM2-D7) ---- */
    await sleep(300);
    const link = await page.eval(`(() => {
      const albums = document.querySelectorAll("main .sheet.top a[href^='#/album/']");
      const last = [...albums].reverse().find((a) => { const r = a.getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth; });
      last.scrollIntoView({ block: "center" });
      const r = last.getBoundingClientRect();
      return [r.left + r.width / 2, r.top + 40];
    })()`);
    await sleep(700);
    const place = (await look()).y;
    await page.tap(link);
    now = await until((s) => s.hash.startsWith("#/album/") && s.page);
    await sleep(400);
    now = await look();
    check("an album opens over Home, at its top", now.hash.startsWith("#/album/") && now.y === 0 && now.tab === "#/home", [now.hash, now.y, now.tab]);
    check("nothing is wider than the screen on an album", now.wide <= 0, now.wide);
    await shot("album");
    await page.eval("history.back()");
    now = await until((s) => s.hash === "#/home" && near(s.y, place, 2));
    check("Back leads to Home, where it was left", place > 400 && now.hash === "#/home" && near(now.y, place, 2), [now.hash, now.y, place]);
    check("the page asked nothing the PC does not know, and nothing went wrong", page.log.length === 0, page.log.slice(0, 4));
  } catch (e) {
    failed.push(`${name}: stopped: ${e.stack ?? e}`);
    await shot("stopped").catch(() => {});
  } finally {
    await page.close();
    pc.close();
  }
  return { name, held, failed };
}

if (!existsSync(path.join(path.dirname(fileURLToPath(import.meta.url)), "../../../ui/dist/remote.html"))) {
  console.error("The phone page is not built. Run: npm --prefix ui run build");
  process.exit(1);
}
const missing = BROWSERS.filter((name) => !find(name));
for (const name of missing) console.log(`${name}: not found, left out (PHONE_${name.toUpperCase()} names one)`);
if (missing.length === BROWSERS.length) process.exit(1);
if (shots) await mkdir(shots, { recursive: true });
const dir = await mkdtemp(path.join(os.tmpdir(), "oxitide-phone-"));
const jobs = BROWSERS.filter((name) => find(name)).flatMap((name) => SCREENS.map(([w, h]) => [name, w, h]));
const results = [];
// Two at a time: more would make each other's fingers late.
const next = async () => {
  for (let job = jobs.shift(); job; job = jobs.shift()) results.push(await run(...job, dir));
};
await Promise.all([next(), next()]);
await rm(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 }).catch(() => {});
for (const { name, held, failed } of results.sort((a, b) => a.name.localeCompare(b.name))) {
  console.log(`${name}: ${held} hold, ${failed.length} do not`);
}
const wrong = results.flatMap((result) => result.failed);
for (const line of wrong) console.log(`  ${line}`);
process.exit(wrong.length ? 1 : 0);
