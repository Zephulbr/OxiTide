// Drives the built phone page with a finger, in Chromium and Firefox, against the stand-in PC (pc.mjs), and compares
// it with the measures of the spec (2026-12-31-oxitide-phone-remote-2-design.md, §5).
//
//   npm --prefix ui run build
//   node scripts/smoke/phone/check.mjs [--browser chromium|firefox] [--width 385] [--part shell|player|pages|extras] [--shots <dir>]
//
// Exit code 0 when every check holds. A headless browser has no address bar, no keyboard and no edge of the screen
// that means Back: those, and how smooth it is, only a phone can show. A finger made by Firefox's test interface
// scrolls nothing (nor does it on a bare page), so there a wheel scrolls the page, and what a finger scrolls elsewhere
// is left out. Firefox's pictures (--shots) are also drawn without the blur behind the glass.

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
/// The bottom, the tabs and the way into the player and out of it; what is in the player; the pages themselves; and
/// where it plays, the sleep timer, the queue's own sheet, hearts and OxiTide's playlists.
const PARTS = ["shell", "player", "pages", "extras"].filter((name) => !option("--part") || name === option("--part"));
const BROWSERS = ["chromium", "firefox"].filter((name) => !option("--browser") || name === option("--browser"));

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
/// `work`, or an error when it takes longer than `ms`: a browser that has died answers nothing at all.
const within = (ms, work) => {
  let timer;
  const late = new Promise((_, reject) => (timer = setTimeout(() => reject(new Error(`no end after ${ms / 1000} s`)), ms)));
  return Promise.race([work, late]).finally(() => clearTimeout(timer));
};

/// Runs in the page: what the checks look at.
const LOOK = `(() => {
  if (!document.body) return {};
  const box = (selector) => {
    const el = document.querySelector(selector);
    if (!el) return null;
    const r = el.getBoundingClientRect(), s = getComputedStyle(el);
    return { x: r.x, y: r.y, w: r.width, h: r.height, right: innerWidth - r.right, below: innerHeight - r.bottom,
      seen: s.visibility !== "hidden" && s.display !== "none" ? Number(s.opacity) : 0 };
  };
  const player = document.querySelector("section.player");
  const pane = player && getComputedStyle(player.querySelector(".pane"));
  const face = document.querySelector(".player .face");
  const list = document.querySelector(".player .scroller");
  return {
    hash: location.hash, y: scrollY, room: document.documentElement.scrollHeight - innerHeight,
    wide: document.documentElement.scrollWidth - innerWidth,
    tab: document.querySelector(".tabs a[aria-current]")?.getAttribute("href"),
    pill: box(".tabs"), plate: box(".tabs .plate"), cover: box(".small > .cover"), glass: box(".small > .glass"),
    words: box(".small .words"), play: box(".small .play"), skip: box(".small .play + .key"),
    title: document.querySelector(".small .words b")?.textContent,
    ring: box(".small .ring"),
    open: !!player && !player.inert && pane.visibility === "visible" && pane.clipPath === "none",
    shut: !!player && player.inert && pane.visibility === "hidden",
    over: face ? face.scrollHeight - face.clientHeight : null,
    list: list ? list.scrollTop : null,
    page: document.querySelector("main .sheet.top h1")?.textContent ?? null,
    message: box(".toast"), keys: box(".player .transport"),
    // In the player: the cover, the place for it, the line round it and what lies on it.
    fly: box(".fly"), deck: box(".deck"), spot: box(".spot"), line: box(".player .ring"), label: box(".hub"), says: box(".says"),
    turned: document.querySelector(".fly .record") ? getComputedStyle(document.querySelector(".fly .record")).rotate : null,
    corners: document.querySelector(".fly") ? parseFloat(getComputedStyle(document.querySelector(".fly")).borderTopLeftRadius) : null,
    louder: box(".over .key:last-child"), quieter: box(".over .key"), playing: document.querySelector(".player h1 .ellipsis")?.textContent,
    seek: box(".seek"), next: box(".next"), sung: document.querySelector(".lyrics [aria-current]")?.textContent.trim() ?? null,
    follow: box(".follow"), chosen: document.querySelector(".player .seg [aria-pressed=true]")?.textContent ?? null,
    seg: box(".player .seg"), under: box(".player .seg .plate"), tools: box(".player .tools"),
    aside: document.querySelector(".player .panes")?.getBoundingClientRect().x ?? null, sheet: document.querySelector("[role=dialog]")?.getAttribute("aria-label") ?? null, sleeve: !!player?.classList.contains("sleeve"),
  };
})()`;

async function run(part, browser, width, height, dir) {
  const pc = createPc({ local: part === "pages" || part === "extras" });
  const port = await pc.listen();
  const page = await launch(browser, dir, { width, height });
  const failed = [];
  let held = 0;
  const name = `${browser} ${width} ${part}`;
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

  const spot = (selector, i = 0) =>
    page.eval(`(() => { const r = document.querySelectorAll(${JSON.stringify(selector)})[${i}].getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);

  async function shell() {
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
    // Not at the edge: a desktop's Firefox has a scrollbar there that a finger drags.
    const side = [width / 2, height * 0.55];
    /// The page glides on after a finger left it, and Firefox takes the next one only to stop that.
    const rest = async () => {
      for (let was = -1, y = (await look()).y; y !== was; y = (await look()).y) {
        was = y;
        await sleep(200);
      }
    };
    await page.scroll(side, 260, 260);
    now = await until((s) => near(s.cover?.w, 56) && s.pill.seen === 0);
    await rest();
    await sleep(300);
    now = await look();
    await shot("away");
    check("scrolling down leaves the cover alone, 56, at the right, 26 from the edge", near(now.cover?.w, 56) && near(now.cover?.right, 26) && near(now.cover?.below, 15), [now.y, now.room, now.cover]);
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
    await page.scroll(side, 260, 260);
    now = await until((s) => s.pill?.seen === 0);
    await rest();
    await page.scroll([side[0], height * 0.3], -160, 200);
    now = await until((s) => s.pill?.seen > 0.99);
    check("scrolling up brings it back too", now.pill?.seen > 0.99, now.pill?.seen);

    /* ---- Tab to tab (RM2-D6), each at its own place (RM2-D5) ---- */
    await rest();
    await page.eval("(scrollTo(0, 1e6), 1)");
    await until((s) => s.pill?.seen === 0);
    await sleep(600);
    now = await look();
    check("at the end of the page it stays away", now.pill?.seen === 0 && near(now.y, now.room, 2) && near(now.cover?.w, 56), [now.y, now.room, now.pill?.seen]);
    await page.scroll([side[0], height * 0.3], -160, 200);
    now = await until((s) => s.pill?.seen > 0.99);
    check("until the page goes up again", now.pill?.seen > 0.99, now.pill?.seen);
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
    await page.drag([width * 0.85, 28], [width * 0.85, 28 + height * 0.55], 320, 0);
    now = await until((s) => s.shut);
    check("pulled down, it goes back", now.shut);
    await sleep(300);

    // From anywhere (RM2-D16). On the outer part of the cover a finger turns the volume; its middle is no exception.
    for (const [what, selector] of [["title", ".player .titles"], ["seek line", ".player .seek"], ["play key", ".player .transport .play"], ["cover", ".player .turner"]]) {
      await page.tap(middle((await look()).words));
      await until((s) => s.open);
      await sleep(250);
      const before = pc.calls.length;
      const start = await spot(selector);
      await page.drag(start, [start[0], Math.min(height - 4, start[1] + height * 0.3)], 160, 0);
      now = await until((s) => s.shut);
      check(`a finger down on the ${what} closes it`, now.shut);
      const done = pc.calls.slice(before).filter((c) => ["play_pause", "seek", "set_volume"].includes(c.method));
      check("and does nothing else", done.length === 0, done);
      await sleep(300);
    }
    now = await look();
    await page.drag(middle(now.words), [middle(now.words)[0], middle(now.words)[1] - 50], 300, 200);
    await sleep(600);
    now = await look();
    check("a short slow pull does not open it", now.shut, now.shut);

    /* ---- The queue scrolls inside the player ---- */
    await page.tap(middle(now.words));
    await until((s) => s.open);
    await sleep(200);
    await page.tap(middle((await look()).next));
    now = await until((s) => s.list !== null);
    await sleep(500);
    const top = (await look()).list;
    await shot("queue");
    await page.drag([width / 2, height * 0.75], [width / 2, height * 0.3], 240, 60);
    await sleep(500);
    now = await look();
    check("the queue scrolls in its own box", now.list > top + 80, [top, now.list]);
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
  }

  async function player() {
    await page.goto(`http://127.0.0.1:${port}/remote`);
    let now = await until((s) => near(s.glass?.right, 10, 0.2), 8000);
    // The tip for the first time has its own check.
    await page.eval(`localStorage.setItem("oxi.volumeTurn", "1")`);
    await page.tap(middle(now.words));
    await until((s) => s.open);
    await sleep(400);
    now = await look();

    /* ---- The cover (RM2-D17) ---- */
    const [cx, cy] = middle(now.deck);
    const size = now.fly.w;
    check("the big cover is in the middle of its place", near(middle(now.fly)[0], cx) && near(middle(now.fly)[1], cy), [middle(now.fly), [cx, cy]]);
    check("it takes what the controls leave", size >= Math.min(now.deck.w - 32, now.deck.h - 46) && size > width * 0.4, [size, now.deck]);
    check("all of it fits", now.over <= 1 && now.wide <= 0, [now.over, now.wide]);
    check("it is a record", near(now.corners, 50), now.corners);
    const other = await until((s) => s.turned !== now.turned, 1000);
    check("that turns", other.turned !== now.turned, other.turned);
    await page.tap(await spot(".player .transport .play"));
    await sleep(1300);
    const stood = (await look()).turned;
    await sleep(300);
    check("and runs out on pause", (await look()).turned === stood, stood);
    await page.tap(await spot(".player .transport .play"));
    const small = await page.eval(`[...document.querySelectorAll(".player header button, .player .face button, .player .face a")].filter((b) => b.matches("button")).map((b) => { const r = b.getBoundingClientRect(); return [b.getAttribute("aria-label") ?? b.textContent.trim(), Math.round(r.width), Math.round(r.height)]; }).filter(([, w, h]) => w < 44 || h < 44)`);
    check("every key is at least 44 each way", small.length === 0, small);

    /* ---- The volume (RM2-D18) ---- */
    const arm = size * 0.44;
    const level = () => pc.state().volume;
    const turn = async (side, dy) => {
      const was = level();
      await page.drag([cx + side * arm, cy - dy / 2], [cx + side * arm, cy + dy / 2], 420, 60);
      await sleep(200);
      return Math.round((level() - was) * 100) / 100;
    };
    const far = size * 0.18;
    const first = await turn(1, far);
    check("a turn clockwise is louder", first > 0.1 && first < 0.4, first);
    now = await look();
    check("the line and the number show it", now.line.seen === 1 && now.says.seen === 1 && now.label.seen === 1, [now.line.seen, now.says.seen]);
    await shot("volume");
    const back = await turn(1, -far);
    check("the other way it is as much quieter", near(back, -first, 0.03), back);
    const left = await turn(-1, -far);
    check("on the left side up is clockwise", left > 0.1, left);
    check("and none of that closed the player", (await look()).open);
    now = await until((s) => s.line.seen === 0, 3000);
    check("the line goes away", now.line.seen === 0, now.line.seen);
    await page.tap([cx - size * 0.3, cy]);
    now = await until((s) => s.louder?.seen === 1);
    check("a tap on the cover brings − and +, 44 wide, on the screen", near(now.louder?.w, 44) && near(now.quieter?.w, 44) && now.louder.right >= 4 && now.quieter.x >= 4, [now.louder, now.quieter]);
    check("over the title, not on it", now.louder.y + now.louder.h <= (await spot(".player .titles"))[1], now.louder);
    let volume = level();
    await page.tap(middle(now.louder));
    await sleep(200);
    check("+ is 2 more", near(level() - volume, 0.02, 0.001), level() - volume);
    volume = level();
    await page.tap([cx, cy]);
    await sleep(200);
    const muted = level();
    await page.tap([cx, cy]);
    await sleep(200);
    check("a tap on the label mutes, another one brings it back", muted === 0 && level() === volume, [muted, level()]);
    await page.tap([cx - size * 0.3, cy]);
    now = await until((s) => !s.louder);
    check("a tap on the cover puts them away", !now.louder);

    /* ---- Next and back (RM2-D19) ---- */
    for (const [way, method, by] of [["right is the next track", "next", 1], ["left is the one before", "queue_jump", -1]]) {
      const [index, was, title] = [pc.state().currentIndex, asked(method), now.playing];
      await page.drag([cx, cy], [cx + by * 110, cy + 3], 160);
      check(`a swipe to the ${way}`, (await past(method, was)) && pc.state().currentIndex === index + by, pc.state().currentIndex - index);
      now = await until((s) => s.playing !== title && near(middle(s.fly)[0], cx, 0.5) && s.fly.seen === 1, 3000);
      check("and its cover is in place", now.playing !== title && near(middle(now.fly)[0], cx, 0.5) && now.fly.seen === 1, [now.playing, middle(now.fly)[0], now.fly.seen]);
      await sleep(200);
    }
    // A finger takes the cover along; a key brings the next one in from the right, and the one before from the left.
    const [onKey, backKey] = [".player .transport .play + .key", ".player .transport .key"];
    /// On which sides the cover is seen while `work` goes on and after: -1 is left.
    const sides = async (work) => {
      await page.eval(`(() => { const at = window.__at = []; const fly = document.querySelector(".fly"); window.__looks = true; (function step() { const r = fly.getBoundingClientRect(); at.push(r.x + r.width / 2 - ${cx}); if (window.__looks) requestAnimationFrame(step); })(); })()`);
      await work();
      await sleep(1000);
      return (await page.eval("(window.__looks = false, window.__at)")).filter((x) => Math.abs(x) > 12).map(Math.sign);
    };
    for (const [name, key, side] of [["next key takes it to the left", onKey, -1], ["previous key to the right", backKey, 1]]) {
      const title = (await look()).playing;
      const off = await sides(async () => {
        await page.tap(await spot(key));
        now = await until((s) => s.playing !== title, 3000);
      });
      check(`the ${name}, and the other comes from there`, now.playing !== title && off[0] === side && off[off.length - 1] === -side, off.join(""));
    }
    // Back before the next one was there: it comes from the left all the same.
    const places = [await spot(onKey), await spot(backKey)];
    const began = pc.state().currentIndex;
    let off = await sides(async () => {
      for (const key of places) await page.tap(key);
    });
    check("on and at once back ends with one from the left", pc.state().currentIndex === began && off[off.length - 1] === -1, off.join(""));
    // A song that cannot play does not turn it round.
    pc.bar([began - 1]);
    off = await sides(() => page.tap(places[1]));
    check("back over a song that cannot play, the one before it comes from the left", pc.state().currentIndex === began - 2 && off[off.length - 1] === -1, [pc.state().currentIndex - began, off.join("")]);
    pc.bar([]);

    /* ---- The seek line (RM2-D20) ---- */
    let was = asked("seek");
    const y = now.seek.y + 18;
    const along = page.drag([now.seek.x + now.seek.w * 0.3, y], [now.seek.x + now.seek.w * 0.75, y], 300, 500);
    await sleep(600);
    check("nothing is sought while the finger is down", asked("seek") === was);
    await shot("seek");
    await along;
    check("and once it lifts, the place under it", await past("seek", was));
    const { durationMs } = pc.state();
    const sought = pc.calls.filter((c) => c.method === "seek").pop()?.params.positionMs;
    check("which is three quarters in", near(sought / durationMs, 0.75, 0.01), sought / durationMs);

    /* ---- The queue and the lyrics (RM2-D21, D30) ---- */
    await page.tap(middle((await look()).next));
    now = await until((s) => s.list !== null && near(s.fly.w, 52, 0.5));
    await sleep(300);
    now = await look();
    const parked = middle(now.spot);
    check("the tile opens the queue, with the cover small above it", near(now.fly.w, 52) && near(middle(now.fly)[0], parked[0]) && near(middle(now.fly)[1], parked[1]), [now.fly, now.spot]);
    was = asked("next");
    await page.drag([width * 0.5, parked[1]], [width * 0.5 + 110, parked[1] + 2], 160);
    check("a swipe there is the next track too", await past("next", was));
    await sleep(900);
    now = await look();
    await shot("queue");
    const even = [now.under.x - now.seg.x, now.under.y - now.seg.y, now.seg.y + now.seg.h - now.under.y - now.under.h];
    check("the two words are where the thumb is, 10 from the corner", near(now.seg.right, 10) && near(now.seg.below, 10) && now.seg.h >= 44, now.seg);
    check("and the plate has 4 on every side", even.every((gap) => near(gap, 4, 0.3)), even);
    check("the queue's own keys are beside them", now.tools?.seen === 1 && near(now.tools.y, now.seg.y) && now.tools.x >= 0 && now.tools.x + now.tools.w < now.seg.x, now.tools);
    was = asked("next") + asked("queue_jump");
    const row = height * 0.55;
    await page.drag([width * 0.5, row], [width * 0.5 - 40, row + 2], 260, 160);
    await sleep(500);
    now = await look();
    check("a short slow swipe over the queue leaves it there", now.chosen === "Queue" && near(now.aside, 0, 0.5), [now.chosen, now.aside]);
    await page.drag([width * 0.8, row], [width * 0.25, row + 4], 180);
    now = await until((s) => s.chosen === "Lyrics" && near(s.aside, -width, 0.5) && s.sung !== null);
    check("a swipe to the left over it brings the lyrics", now.chosen === "Lyrics" && near(now.aside, -width, 0.5) && now.sung !== null, [now.chosen, now.aside, now.sung]);
    now = await until((s) => s.tools === null);
    check("and its keys are gone with it", now.tools === null, now.tools);
    await page.drag([width * 0.25, row], [width * 0.8, row + 4], 180);
    now = await until((s) => s.chosen === "Queue" && near(s.aside, 0, 0.5) && s.tools?.seen === 1);
    check("and one to the right the queue", now.chosen === "Queue" && near(now.aside, 0, 0.5) && now.follow === null, [now.chosen, now.aside]);
    check("with the same track playing", asked("next") + asked("queue_jump") === was);
    was = asked("seek");
    await page.tap(await spot(".player .seg button", 1));
    now = await until((s) => s.sung !== null);
    await sleep(700);
    check("the lyrics follow the song", now.sung !== null, now.sung);
    await shot("lyrics");
    // The line after the one that is sung.
    await page.tap(await page.eval(`(() => { const r = document.querySelector(".lyrics [aria-current]").nextElementSibling.getBoundingClientRect(); return [r.x + 60, r.y + r.height / 2]; })()`));
    check("a tap on a line goes there", await past("seek", was));
    await page.drag([width / 2, height * 0.7], [width / 2, height * 0.5], 200, 40);
    now = await until((s) => s.follow?.seen === 1);
    check("a finger that scrolls them stops the following", now.follow?.seen === 1 && now.follow.h >= 44, now.follow);
    // Chromium takes a tap while they still glide for the end of that.
    await sleep(700);
    await page.tap(middle(now.follow));
    now = await until((s) => !s.follow);
    check("and the key takes it up again", !now.follow);
    await page.drag([width * 0.45, parked[1]], [width * 0.45, parked[1] + height * 0.4], 200);
    now = await until((s) => s.list === null && near(s.fly.w, size, 0.5));
    check("pulled down by the small cover, the big one is back, and the player stays", now.open && near(now.fly.w, size, 0.5), [now.open, now.fly.w]);
    await sleep(200);
    const title = await spot(".player .titles");
    const raise = async () => {
      await page.drag(title, [title[0], title[1] - height * 0.35], 200);
      const seen = await until((s) => s.list !== null && near(s.fly.w, 52, 0.5));
      await sleep(300);
      return seen;
    };
    now = await raise();
    check("a finger up brings the queue", now.list !== null && now.open, now.list);

    /* ---- From its top the queue goes down with a finger (RM2-D37) ---- */
    const pull = (from = row) => page.drag([width * 0.5, from], [width * 0.5, Math.min(height - 4, from + height * 0.35)], 200);
    const lay = async (top) => {
      await page.eval(`(() => { document.querySelector(".player .scroller").scrollTop = ${top}; return 1; })()`);
      await sleep(150);
    };
    await lay(120);
    await pull();
    await sleep(600);
    now = await look();
    check("a finger down on the queue scrolls it while there is more above", now.list !== null && near(now.fly.w, 52, 0.5), [now.list, now.fly.w]);
    await lay(0);
    was = asked("queue_jump");
    await pull();
    now = await until((s) => s.list === null && near(s.fly.w, size, 0.5));
    check("the next one, from its top, brings the cover back", now.list === null && now.open && near(now.fly.w, size, 0.5), [now.list, now.open]);
    check("and plays nothing it went over", asked("queue_jump") === was);
    await sleep(200);
    await raise();
    await lay(0);
    await page.drag([width * 0.5, height * 0.7], [width * 0.5, height * 0.4], 240, 60);
    await sleep(500);
    now = await look();
    check("a finger up from there scrolls as ever", now.open && now.list > 60, now.list);
    await page.eval("history.back()");
    await until((s) => s.list === null && near(s.fly.w, size, 0.5));

    /* ---- The other shape (RM2-D17) ---- */
    pc.say({ coverShape: "sleeve" });
    const upright = (s) => s.sleeve && s.corners < 2 && ["none", "0deg", ""].includes(s.turned);
    now = await until(upright);
    check("the PC's sleeve is this one's too, upright and still", upright(now), [now.corners, now.turned]);
    check("it has no label", now.label.seen === 0, now.label.seen);
    await sleep(500);
    await page.tap([cx - size * 0.3, cy]);
    now = await until((s) => s.louder?.seen === 1 && s.label.seen === 1);
    check("but one comes up with the volume", now.label.seen === 1 && now.louder?.seen === 1, now.label.seen);
    await shot("sleeve");
    await page.tap(await spot(".player header .icon-btn", 1));
    await until((s) => s.sheet !== null);
    await sleep(300);
    await page.tap(await page.eval(`(() => { const all = document.querySelectorAll("[role=dialog] button"); const one = [...all].find((b) => b.textContent.trim() === "Remote settings"); one.scrollIntoView({ block: "center" }); const r = one.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`));
    now = await until((s) => s.sheet === "Remote settings");
    await sleep(300);
    await page.tap(await spot(".shapes button", 1));
    now = await until((s) => !s.sleeve);
    check("Remote settings have a shape of its own", now.sheet === "Remote settings" && !now.sleeve, [now.sheet, now.sleeve]);
    check("nothing is wider than the screen there", now.wide <= 0, now.wide);
    /* ---- Light or dark (RM2-D35) ---- */
    const looks = () => page.eval("[document.documentElement.dataset.theme, getComputedStyle(document.body).color].join()");
    const before = await looks();
    const opposite = before.startsWith("dark") ? "light" : "dark";
    await page.tap(await spot(".themes button", opposite === "light" ? 1 : 2));
    await sleep(300);
    const chosen = await looks();
    check("and a look of its own", chosen.startsWith(opposite) && chosen !== before, chosen);
    await shot("settings");
    await page.tap(await spot(".themes button", 0));
    await sleep(300);
    check("until the phone's is chosen again", (await looks()) === before, await looks());
    await page.eval("history.back()");
    await until((s) => s.sheet === null);

    /* ---- All that it can have to say at once (RM2-D22) ---- */
    pc.say({ volumeFixed: true, bitPerfect: true, dspStages: ["EQ", "ReplayGain"], castAvailable: true, castDevice: "The living room's big old player" });
    await sleep(700);
    now = await look();
    check("with a cast and every badge all of it still fits", now.over <= 1 && now.wide <= 0, [now.over, now.wide]);
    check("and there is a cover", now.fly.w >= 80, now.fly.w);
    was = asked("set_volume");
    const [x, z] = middle(now.deck);
    await page.drag([x + now.fly.w * 0.44, z - 25], [x + now.fly.w * 0.44, z + 25], 420, 60);
    now = await until((s) => s.message !== null, 1000);
    check("a turn at a fixed volume says so, and changes nothing", now.message !== null && asked("set_volume") === was && now.open, now.message);
    await shot("full");
  }

  /// The boxes of all that `selector` finds, and how well they show.
  const boxes = (selector) =>
    page.eval(`[...document.querySelectorAll(${JSON.stringify(selector)})].map((el) => { const r = el.getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height, right: innerWidth - r.right, seen: Number(getComputedStyle(el).opacity) }; })`);
  const one = async (selector) => (await boxes(selector))[0] ?? null;
  /// Waits until `is` holds of the first one, and returns it either way.
  const have = async (selector, is = (box) => box !== null, ms = 2500) => {
    let box = await one(selector);
    for (const end = Date.now() + ms; !is(box) && Date.now() < end; box = await one(selector)) await sleep(50);
    return box;
  };
  const text = (selector) => page.eval(`document.querySelector(${JSON.stringify(selector)})?.textContent.trim() ?? null`);
  const says = async (selector, what, ms = 2500) => {
    let now = await text(selector);
    for (const end = Date.now() + ms; now !== what && Date.now() < end; now = await text(selector)) await sleep(50);
    return now === what;
  };
  /// Follows a link to `hash`, and waits for what is there.
  const go = async (hash) => {
    await page.eval(`(() => { const a = document.createElement("a"); a.href = ${JSON.stringify(hash)}; document.body.append(a); a.click(); a.remove(); })()`);
    for (const end = Date.now() + 3000; Date.now() < end; await sleep(50)) {
      if (await page.eval(`location.hash === ${JSON.stringify(hash)} && !document.querySelector("main .sheet.top [aria-busy]")`)) break;
    }
    await sleep(450);
  };

  async function extras() {
    /// The row or the key of the open sheet that begins with `label`, brought into sight.
    const choice = (label) =>
      page.eval(`(() => { const el = [...document.querySelectorAll("[role=dialog] button")].find((b) => b.textContent.trim().startsWith(${JSON.stringify(label)})); if (!el) return null; el.scrollIntoView({ block: "nearest" }); const r = el.getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height, off: el.disabled, on: el.getAttribute("aria-pressed") === "true", text: el.textContent.trim() }; })()`);
    const press = async (label) => {
      let box = await choice(label);
      for (const end = Date.now() + 2500; (!box || box.off) && Date.now() < end; box = await choice(label)) await sleep(50);
      if (!box || box.off) return check(`“${label}” can be pressed`, false, box);
      await page.tap(middle(box));
    };
    /// Waits for the sheet called `name`, and looks whether all of it can be reached.
    const sheet = async (name) => {
      const now = await until((s) => s.sheet === name);
      await sleep(300);
      check(`the sheet “${name}” comes up`, now.sheet === name, now.sheet);
      const box = await have("[role=dialog]", (it) => it?.seen === 1 && near(it.y + it.h, height, 1.5));
      const rows = await boxes("[role=dialog] button");
      check("from the bottom, as wide as the screen", near(box?.x, 0) && near(box?.right, 0) && near(box.y + box.h, height, 1.5) && box.y >= 0, box);
      check("with rows of at least 44", rows.every((row) => row.h >= 44), rows.map((row) => row.h));
      check("and nothing is wider than the screen", (await look()).wide <= 0);
    };
    const gone = () => until((s) => s.sheet === null);
    const last = (method) => pc.calls.filter((c) => c.method === method).pop()?.params;

    await page.goto(`http://127.0.0.1:${port}/remote`);
    let now = await until((s) => near(s.glass?.right, 10, 0.2) && s.room > 800, 8000);
    await sleep(400);
    now = await look();
    await page.tap(middle(now.words));
    now = await until((s) => s.open);
    await sleep(500);

    /* ---- Where it plays (RM2-D27) ---- */
    const top = ".player header .where";
    const place = `${top} b span`;
    check("the player's top says where it plays", await says(place, "System default"), await text(place));
    check("and is a key of at least 44", (await one(top)).h >= 44, await one(top));
    await page.tap(middle(await one(top)));
    await sheet("Where it plays");
    check("the one in use is marked", (await choice("System default"))?.on === true);
    const reads = async (label, what) => {
      for (const end = Date.now() + 2500; !(await choice(label))?.text.includes(what) && Date.now() < end; ) await sleep(50);
      return (await choice(label))?.text.includes(what) === true;
    };
    check("TIDAL Connect's players are there once the PC has looked", (await reads("Streamer", "Available")) && (await choice("Kitchen"))?.off === true, await choice("Streamer"));
    await shot("where");
    await press("USB DAC");
    await sheet("Play at full volume?");
    await shot("louder");
    check("the PC still plays where it did", pc.state().output.name === null);
    let was = asked("remote_set_output");
    await press("Play at 100%");
    check("after a yes it goes there", (await past("remote_set_output", was)) && last("remote_set_output").fullVolume === true && (await says(place, "USB DAC")), await text(place));
    await gone();
    await page.tap(middle(await one(top)));
    await until((s) => s.sheet !== null);
    await press("Headphones");
    check("one that cannot be opened is named", await says(".toast", "Couldn't switch to Headphones."), await text(".toast"));
    await page.tap(middle(await one(top)));
    await until((s) => s.sheet !== null);
    await press("Streamer upstairs");
    check("a TIDAL Connect player takes over", await says(place, "Streamer upstairs"), await text(place));
    await sleep(400);
    now = await look();
    check("and all of the player still fits", now.over <= 1 && now.wide <= 0, [now.over, now.wide]);
    await page.tap(middle(await one(top)));
    await until((s) => s.sheet !== null);
    await press("System default");
    check("and the PC takes it back", (await says(place, "System default")) && pc.state().castDevice === null, await text(place));
    await gone();
    await sleep(300);

    /* ---- The sleep timer (RM2-D28) ---- */
    const moon = ".player .moon";
    const round = await one(moon);
    check("the moon is a round key of at least 44", round.w >= 44 && near(round.w, round.h), round);
    await page.tap(middle(round));
    await sheet("Sleep timer");
    await shot("sleep");
    await press("30 minutes");
    await gone();
    await have(`${moon} small`);
    await sleep(300);
    const [left, key] = [await one(`${moon} small`), await one(moon)];
    check("set, it says what is left", /^(30:00|29:5\d)$/.test(await text(`${moon} small`)), await text(`${moon} small`));
    check("inside the key, which stays as it was", near(key.w, round.w) && near(key.h, round.h) && left.w <= key.w - 6 && left.y > key.y && left.y + left.h < key.y + key.h, [left, key]);
    const before = await text(`${moon} small`);
    await sleep(1200);
    check("and counts down", (await text(`${moon} small`)) !== before, before);
    await shot("moon");
    await page.tap(middle(round));
    await until((s) => s.sheet === "Sleep timer");
    await sleep(300);
    check("the sheet marks it", (await choice("30 minutes"))?.on === true);
    await press("Turn off");
    await gone();
    check("off, the moon is only a moon", await have(`${moon} small`, (box) => box === null).then((box) => box === null));

    /* ---- The queue (RM2-D29) ---- */
    await page.tap(middle(now.next));
    now = await until((s) => s.list !== null && near(s.fly.w, 52, 0.5));
    await sleep(400);
    const length = pc.state().queueLen;
    const gap = await page.eval(`(() => { const all = [...document.querySelectorAll(".player .scroller li")]; const i = all.findIndex((li) => li.getAttribute("aria-current") === "true") + 2; const r = [...all[i].querySelectorAll("button")].find((b) => b.getAttribute("aria-label")?.startsWith("Remove")).getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
    was = asked("queue_remove");
    await page.tap(gap);
    check("a row can be taken out", (await past("queue_remove", was)) && pc.state().queueLen === length - 1, pc.state().queueLen);
    was = asked("queue_insert");
    const undo = await have(".toast button");
    await sleep(300);
    const said = await one(".toast");
    check("what it says is at the bottom, where the thumb is", said.y > height * 0.6 && said.y + said.h < height - 40, said);
    await page.tap(middle((await one(".toast button")) ?? undo));
    const back = (await past("queue_insert", was)) ? last("queue_insert") : null;
    check("and Undo puts it back where it was, with its links", back?.index === pc.state().currentIndex + 2 && !!back.items[0].album_id && pc.state().queueLen === length, back);
    const more = ".player .tools .icon-btn:first-child";
    await sleep(700);
    await page.tap(middle(await one(more)));
    await sheet("Queue");
    await press("Save as playlist");
    await sheet("Save queue as playlist");
    const field = "[role=dialog] input";
    check("the name can be typed over at once", await page.eval(`(() => { const box = document.querySelector(${JSON.stringify(field)}); return document.activeElement === box && box.value.startsWith("Queue, ") && box.selectionEnd === box.value.length; })()`));
    await shot("save");
    await page.eval(`(() => { const box = document.querySelector(${JSON.stringify(field)}); box.value = "For the drive"; box.dispatchEvent(new Event("input", { bubbles: true })); })()`);
    await press("Save");
    check("it says what it saved", (await have(".toast button")) !== null && (await text(".toast")).startsWith("Saved as For the drive"), await text(".toast"));
    await sleep(300);
    await page.tap(middle(await one(more)));
    await until((s) => s.sheet === "Queue");
    await press("Clear what comes next");
    await sheet("Clear what comes next?");
    was = asked("queue_clear_next");
    await press("Clear what comes next");
    check("only what comes is cleared", (await past("queue_clear_next", was)) && pc.state().queueLen === pc.state().currentIndex + 1 && pc.state().playing, pc.state().queueLen);
    await gone();
    await sleep(400);
    await shot("queue");
    await page.eval("history.back()");
    await until((s) => s.list === null);
    await page.eval("history.back()");
    await until((s) => s.shut);

    /* ---- OxiTide's playlists (RM2-D26) ---- */
    await go("#/library");
    const tile = await page.eval(`(() => { const el = [...document.querySelectorAll("main .sheet.top a[href^='#/oxitide/']")].find((a) => a.textContent.includes("For the drive")); el.scrollIntoView({ block: "center" }); const r = el.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
    await sleep(500);
    await shot("library-own");
    await page.tap(tile);
    now = await until((s) => s.page === "For the drive");
    await sleep(700);
    check("the saved one is in the Library, and opens", now.page === "For the drive" && (await boxes("main .sheet.top [data-song]")).length > 0, now.page);
    await go("#/oxitide/made-up-0");
    now = await look();
    check("one with songs from everywhere shows them all", now.page === "Ferry and home" && now.wide <= 0 && (await boxes("main .sheet.top [data-song]")).length > 10, [now.page, now.wide]);
    await shot("oxitide");
    was = asked("play_tracks");
    await page.tap(middle(await one(".keys .play")));
    const kinds = (await past("play_tracks", was)) ? new Set(last("play_tracks").items.map((item) => item.track_id.split(":")[0])) : new Set();
    check("and plays them all", kinds.has("tidal") && kinds.has("local"), [...kinds]);

    /* ---- Hearts for the PC's files, and Add to playlist (RM2-D26) ---- */
    await go("#/local/tracks");
    await have(".keys .fill");
    await sleep(400);
    const keys = await boxes(".keys .bar button");
    // On the narrowest phone five of them are a little less than a finger wide, and as high as ever.
    check("five keys fit in one row", keys.length === 5 && keys.every((one) => one.w >= (width < 340 ? 37 : 42)) && (await one(".keys")).x >= 10 && near((await one(".keys")).right, 10), keys.map((one) => one.w));
    const songs = () => page.eval(`document.querySelector("main .sheet.top .lead .note, main .sheet.top header .muted, main .sheet.top .note")?.textContent.trim() ?? null`);
    const all = await songs();
    await page.tap(middle(await one(".keys .fill")));
    await have(".keys .fill.on");
    await sleep(500);
    check("the heart leaves only the hearted ones", (await songs()) !== all && (await songs())?.includes("Only favorites") && last("get_track_summaries")?.refs.length > 0, [all, await songs()]);
    await shot("hearted");
    const rest = async () => {
      const [r] = await boxes("main .sheet.top [data-song]");
      await page.drag([width * 0.6, r.y + r.h / 2], [width * 0.6, r.y + r.h / 2], 700);
      await until((s) => s.sheet !== null);
      await sleep(300);
    };
    await rest();
    check("a file's menu knows its heart", (await choice("Remove from favorites")) !== null, await page.eval(`document.querySelector("[role=dialog]")?.textContent`));
    const song = last("get_track_summaries").refs[0];
    pc.heart("track", song, false);
    await sleep(300);
    check("and hears of one that is taken away on the PC", (await choice("Add to favorites")) !== null);
    await shot("menu-file");
    was = asked("set_favorite");
    await press("Add to favorites");
    check("a tap gives it back", (await past("set_favorite", was)) && last("set_favorite").item.ref === song && last("set_favorite").favorite === true, last("set_favorite"));
    await gone();
    await rest();
    const free = [await one(".toast"), await one("[role=dialog]")];
    check("a message keeps clear of the sheet", free[0] !== null && free[0].y + free[0].h <= free[1].y, free);
    await press("Add to playlist");
    await sheet("Add to playlist");
    check("a file goes only into OxiTide's playlists", (await choice("Kitchen radio")) !== null && (await choice("Kitchen dancing")) === null);
    await shot("add-to");
    was = asked("oxitide_playlist_add");
    await press("Kitchen radio");
    check("and is added there", (await past("oxitide_playlist_add", was)) && last("oxitide_playlist_add").items[0].track_id === song && (await says(".toast", "Added to Kitchen radio")), await text(".toast"));
    // Scrolled away the five keys lie beside the cover that stays.
    await gone();
    await page.tap(middle(await one(".keys .fill")));
    await have(".keys .fill:not(.on)");
    await sleep(600);
    for (let y = 60; y <= 700; y += 80) { await page.eval(`window.scrollTo(0, ${y})`); await sleep(30); }
    await have(".keys", (box) => near(box?.h, 56));
    now = await until((s) => near(s.cover.w, 56) && s.pill.seen === 0);
    await sleep(300);
    now = await look();
    const bar = await one(".keys");
    const beside = await boxes(".keys .bar button");
    check("five keys fit beside the cover that stays", bar.x >= 9 && near(now.glass.x - bar.x - bar.w, 10) && beside.every((one) => one.x >= bar.x && one.x + one.w <= bar.x + bar.w + 0.5), [bar, now.glass]);
    await shot("five-keys");
  }

  async function pages() {
    /// Where `selector` is in every frame of the next `ms`.
    const follow = (selector, ms) =>
      page.eval(`(() => { const at = window.__at = []; const end = performance.now() + ${ms}; (function step() { const el = document.querySelector(${JSON.stringify(selector)}); if (el) { const r = el.getBoundingClientRect(); at.push([r.x, r.y, r.width]); } if (performance.now() < end) requestAnimationFrame(step); })(); })()`);
    const apart = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);

    await page.goto(`http://127.0.0.1:${port}/remote`);
    let now = await until((s) => near(s.glass?.right, 10, 0.2) && s.room > 800, 8000);
    await sleep(400);

    /* ---- The tapped cover becomes the page's, and goes back (RM2-D9) ---- */
    const art = "main .sheet.top a[href^='#/album/'] .art";
    const tile = await one(art);
    const from = [tile.x, tile.y, tile.w];
    await follow("main .sheet.over.top [data-cover]", 900);
    await page.tap(middle(tile));
    await sleep(1000);
    let at = await page.eval("window.__at");
    const cover = await one("main .sheet.top [data-cover]");
    const place = [cover.x, cover.y, cover.w];
    check("the album's cover comes from the tapped one", at.length > 3 && apart(at[0], from) < apart(at[0], place), [at[0], from, place]);
    check("and ends in the middle of the page", near(cover.x, cover.right) && apart(at[at.length - 1], place) < 2, cover);
    now = await look();
    check("the page has its name", !!now.page && now.hash.startsWith("#/album/"), now.page);
    await follow("main > [data-cover]", 700);
    await page.eval("history.back()");
    await sleep(900);
    at = await page.eval("window.__at");
    // It is taken away as it lands, so the last frame there is may be a little before that.
    check("on Back it goes to its place again", at.length > 3 && apart(at[at.length - 1], from) < 0.1 * apart(place, from), [at.length, at[at.length - 1], from, place]);
    check("and nothing is left behind", (await boxes("main > [data-cover]")).length === 0 && (await one(art)).seen === 1);

    /* ---- The page's top (RM2-D8) ---- */
    await go("#/playlist/made-up-0");
    const name = "main .sheet.top .bar .name";
    const piece = (await boxes("main .sheet.top .bar .piece"));
    check("the page's top is Back on glass of 52", piece.length === 1 && near(piece[0].w, 52) && near(piece[0].h, 52) && near(piece[0].x, 10) && near(piece[0].y, 8), piece);
    check("with no title beside it while the page's own is there", (await one(name)).seen === 0);

    /* ---- The page's keys, where the thumb is (RM2-D34) ---- */
    const keysAt = ".keys";
    const all = ".keys .bar button";
    const labels = () => page.eval(`[...document.querySelectorAll(${JSON.stringify(all)})].filter((el) => getComputedStyle(el).visibility !== "hidden").map((el) => el.getAttribute("aria-label"))`);
    let keys = await have(keysAt, (box) => box?.seen === 1 && near(box.w, 190));
    now = await look();
    check("the keys are 52 high, 10 over the small player, at its right end", near(keys.h, 52) && near(keys.w, 190) && near(keys.right, 10) && near(now.cover.y - keys.y - keys.h, 10), [keys, now.cover]);
    check("from the left the menu, Play, Shuffle and the search", (await labels()).join() === "More for Sunday, slowly,Play,Shuffle,Filter tracks", await labels());
    // Further than it takes for the bottom to make room.
    for (let y = 60; y <= 700; y += 80) { await page.eval(`window.scrollTo(0, ${y})`); await sleep(30); }
    const title = await have(name, (box) => box?.seen === 1);
    check("scrolled away, the title stands at the top, in the middle", title.seen === 1 && near(title.x + title.w / 2, width / 2, 2) && near((await one("main .sheet.top .bar .piece")).y, 8), title);
    keys = await have(keysAt, (box) => near(box?.h, 56));
    now = await until((s) => near(s.cover.w, 56) && s.pill.seen === 0);
    await sleep(300);
    now = await look();
    keys = await one(keysAt);
    check("and the keys are beside the cover that stays", near(now.glass.x - keys.x - keys.w, 10) && near(middle(keys)[1], middle(now.glass)[1]) && near(keys.w, 190), [keys, now.glass]);
    await shot("page-top");
    let was = asked("play_page_items");
    await page.tap(middle((await boxes(all))[1]));
    check("Play plays the page", await past("play_page_items", was));
    for (const end = Date.now() + 2500; (await labels())[1] !== "Pause" && Date.now() < end; ) await sleep(50);
    check("and is Pause now", (await labels())[1] === "Pause", await labels());
    const play = (await boxes(all))[1];
    await page.tap(middle((await boxes(all))[3]));
    await have(keysAt, (box) => near(box?.x, 10));
    await sleep(350);
    const field = await one(".keys input");
    keys = await one(keysAt);
    check("a tap opens the search, and the keys go to the left", near(keys.x, 10) && near(now.glass.x - keys.x - keys.w, 10) && (await boxes(all))[1].x < play.x && field.w >= (width < 360 ? 64 : 80), [keys, field]);
    check("with the keyboard", await page.eval(`document.activeElement?.matches(".keys input") ?? false`));
    await shot("page-search");
    await page.eval(`(() => { const box = document.querySelector(".keys input"); box.value = "carousel"; box.dispatchEvent(new Event("input", { bubbles: true })); })()`);
    await sleep(400);
    const found = await boxes("main .sheet.top [data-song]");
    check("what is found is on the screen", found.length > 0 && found.length < 10 && found[0].y >= 52 && found[0].y < height - 200, found.length);
    await page.tap(middle((await boxes(all))[(await labels()).length === 4 ? 3 : (await boxes(all)).length - 1]));
    keys = await have(keysAt, (box) => near(box?.w, 190));
    check("× closes it, and all of the list is there", near(keys.w, 190) && (await boxes("main .sheet.top [data-song]")).length > 10, keys);
    await page.eval("window.scrollTo(0, 0)");
    check("the record is half out of the sleeve", (await boxes("main .sheet.top .jacket.out")).length === 1);
    await sleep(700);
    now = await look();
    check("which stays on the screen", now.wide <= 0, now.wide);
    await shot("page-playing");

    /* ---- A song under a finger (RM2-D15, D23) ---- */
    const row = async (i) => {
      const y = await page.eval(`(() => { const el = document.querySelectorAll("main .sheet.top [data-song]")[${i}]; el.scrollIntoView({ block: "center", behavior: "instant" }); const r = el.getBoundingClientRect(); return r.top + r.height / 2; })()`);
      await sleep(300);
      return y;
    };
    let y = await row(6);
    was = asked("queue_play_next");
    await page.drag([70, y], [70 + 120, y + 3], 220, 60);
    check("pulled to the right a song plays next", await past("queue_play_next", was));
    const undo = await have(".toast button");
    await shot("page-undo");
    was = asked("queue_remove");
    await page.tap(middle(undo));
    check("Undo takes it out again", await past("queue_remove", was));
    await sleep(700);
    was = [asked("queue_play_next"), asked("play_page_items")];
    y = await row(8);
    await page.drag([70, y], [70 + 55, y + 2], 260, 160);
    await sleep(500);
    const song = (await boxes("main .sheet.top [data-song] .in"))[8];
    check("a short slow pull does nothing, and the song is back", asked("queue_play_next") === was[0] && near(song.x, 0), song.x);
    await sleep(500);
    await page.drag([width * 0.7, y], [width * 0.7, y], 700);
    now = await until((s) => s.sheet !== null);
    const held8 = await page.eval(`document.querySelectorAll("main .sheet.top [data-song] .title")[8].textContent`);
    check("a finger that rests on a song opens its menu", now.sheet === held8, [now.sheet, held8]);
    check("and plays nothing", asked("play_page_items") === was[1]);
    await page.eval("history.back()");
    now = await until((s) => s.sheet === null);
    await sleep(400);
    const before = (await look()).y;
    await page.drag([width * 0.5, y], [width * 0.5, y - 180], 240, 40);
    await sleep(700);
    now = await look();
    check("up and down on a song scrolls the page", now.y > before + 100, [before, now.y]);
    check("and is no swipe", asked("queue_play_next") === was[0] && now.sheet === null, now.sheet);
    await sleep(500);

    /* ---- Explore's search (RM2-D24) ---- */
    await go("#/explore");
    const barAt = ".search .bar";
    let bar = await have(barAt, (box) => box?.seen === 1 && near(box.h, 52));
    now = await look();
    check("the search bar is 52 high, 10 over the small player, 10 from the sides", near(bar.h, 52) && near(now.cover.y - bar.y - bar.h, 10) && near(bar.x, 10) && near(bar.right, 10), [bar, now.cover]);
    const swipe = [[width * 0.75, middle(bar)[1]], [width * 0.75 - 90, middle(bar)[1] + 2]];
    const chosen = ".search .source [aria-pressed=true]";
    await page.drag(...swipe, 160);
    check("a swipe along it goes to the PC's own files", await says(chosen, "Local"), await text(chosen));
    now = await look();
    check("and not to another tab", now.hash === "#/explore", now.hash);
    check("which are there to browse", await says("main .sheet.top div:not([hidden]) > div:not([hidden]) > .section-title", "New in your files", 1500) || (await page.eval(`[...document.querySelectorAll("main .sheet.top .section-title")].some((h) => h.offsetParent && h.textContent.trim() === "New in your files")`)));
    await shot("explore-local");
    await sleep(700);
    await page.drag(...swipe, 160);
    check("another one comes back to TIDAL", await says(chosen, "TIDAL"), await text(chosen));
    await sleep(700);
    await page.tap(middle(await one(".search .field")));
    bar = await have(barAt, (box) => near(box?.h, 56));
    await sleep(300);
    bar = await one(barAt);
    now = await until((s) => s.pill.seen === 0 && near(s.cover.w, 56));
    check("typing, it lies beside the cover and the tabs are gone", near(now.glass.x - bar.x - bar.w, 10) && near(bar.h, 56) && now.pill.seen === 0, [bar, now.glass, now.pill.seen]);
    check("and the box has the finger's focus", await page.eval(`document.activeElement?.matches(".search input") ?? false`));
    const type = (what) => page.eval(`(() => { const box = document.querySelector(".search input"); box.value = ${JSON.stringify(what)}; box.dispatchEvent(new Event("input", { bubbles: true })); })()`);
    await type("low orbit");
    const best = await have("main .sheet.top .best");
    check("what it finds has the best match on top", best !== null);
    check("with a key of at least 44", (await one("main .sheet.top .best .key"))?.w >= 44);
    check("nothing is wider than the screen", (await look()).wide <= 0);
    await page.eval(`document.querySelector(".search form").requestSubmit()`);
    bar = await have(barAt, (box) => near(box?.h, 52));
    check("sent off, the tabs are back under it", near(bar.h, 52) && !(await page.eval(`document.activeElement?.matches("input") ?? false`)), bar);
    await sleep(500);
    await shot("explore-found");
    await page.tap(middle(await one(".search .field")));
    await have(barAt, (box) => near(box?.h, 56));
    await type("");
    const recent = await have(".search .recent");
    await sleep(350);
    check("empty, it has the last searches over it, on the screen", recent !== null && (await one(".search .recent")).y >= 0 && near((await one(".search .recent")).w, width - 20), recent);
    await shot("explore-recent");
    const again = await boxes(".search .recent button");
    check("each at least 44 high", again.length === 2 && again.every((key) => key.h >= 44), again);
    await page.tap(middle(again[0]));
    check("and a tap searches again", (await have("main .sheet.top .best")) !== null && (await page.eval(`document.querySelector(".search input").value`)) === "low orbit");
    await type("");

    /* ---- The Library keeps what was chosen (RM2-D25) ---- */
    await sleep(700);
    await go("#/library");
    const source = ".keys .source [aria-pressed=true]";
    const pick = async (selector, i) => page.tap(middle((await boxes(selector))[i]));
    await have(".keys .source button", (box) => box?.w > 40);
    const well = await one(".keys .source");
    await page.drag([well.x + well.w - 12, middle(well)[1]], [well.x + well.w - 12 - 80, middle(well)[1] + 2], 160);
    check("a swipe along the Library's keys goes to the files' side", await says(source, "Local"), await text(source));
    check("and to no other tab", (await look()).hash === "#/library");
    await sleep(700);
    await pick(".keys [aria-label='Sort by']", 0);
    await until((s) => s.sheet === "Sort by");
    await sleep(300);
    await pick("[role=dialog] li button", 1);
    await until((s) => s.sheet === null);
    await sleep(400);
    const first = await text("main .sheet.top .shelf a .title, main .sheet.top .grid a .title");
    await page.goto(`http://127.0.0.1:${port}/remote?again#/library`);
    check("a reload finds it as it was", (await says(source, "Local", 6000)) && (await says("main .sheet.top .shelf a .title, main .sheet.top .grid a .title", first)), [await text(source), first]);

    /* ---- Every page fits ---- */
    await sleep(500);
    for (const hash of [
      "#/home", "#/foryou", "#/mixes", "#/library", "#/favorites/tracks", "#/favorites/mixes", "#/history", "#/local/tracks", "#/local/mixes",
      "#/album/104", "#/artist/4", "#/playlist/made-up-0", "#/oxitide/made-up-0", "#/local/album/rec3", "#/local/artist/band2", "#/local/mix/recent", "#/page/genre_pop/Pop",
    ]) {
      await go(hash);
      now = await look();
      check(`nothing is wider than the screen on ${hash}`, now.wide <= 0, now.wide);
      const fails = await text("main .sheet.top .state");
      check(`and ${hash} has something to show`, fails === null && (await page.eval(`document.querySelectorAll("main .sheet.top a, main .sheet.top [data-song]").length`)) > 0, fails);
      // Some take a finger a little beyond their edge, with a box of their own (`::after`).
      const least = width < 340 && hash === "#/local/tracks" ? 37 : 44;
      const little = await page.eval(`[...document.querySelectorAll("main .sheet.top :is(.key, .icon-btn, .main):not([inert]), .keys .bar button")].map((b) => { const r = b.getBoundingClientRect(); const more = getComputedStyle(b, "::after"); const by = (side) => more.position === "absolute" && more.content !== "none" ? Math.max(0, -parseFloat(more[side]) || 0) : 0; return [b.getAttribute("aria-label") ?? b.textContent.trim(), Math.round(r.width + by("left") + by("right")), Math.round(r.height + by("top") + by("bottom"))]; }).filter(([, w, h]) => w > 0 && (w < ${least} || h < 44)).slice(0, 3)`);
      check(`with no key too small for a finger on ${hash}`, little.length === 0, little);
    }

    /* ---- A PC without TIDAL (RM2-D23) ---- */
    const other = createPc({ tidal: false, local: true });
    try {
      const at = await other.listen();
      await page.goto(`http://127.0.0.1:${at}/remote`);
      now = await until((s) => s.hash === "#/library" && s.page === "Library", 8000);
      check("without TIDAL a bare address opens the Library", now.hash === "#/library" && now.page === "Library", [now.hash, now.page]);
      check("which has no sources to choose from", (await boxes(".keys .source")).length === 0 && (await boxes(".keys .bar button")).length === 1);
      await go("#/home");
      check("and Home has the mixes of the PC's own files", await says("main .sheet.top .section-title", "Mixes from your files"), await text("main .sheet.top .section-title"));
    } finally {
      await page.goto("about:blank");
      other.close();
    }
  }

  try {
    await within(150_000, { shell, player, pages, extras }[part]());
    check("the page asked nothing the PC does not know, and nothing went wrong", page.log.length === 0, page.log.slice(0, 4));
  } catch (e) {
    failed.push(`${name}: stopped: ${e.stack ?? e}`);
    await within(5000, shot("stopped")).catch(() => {});
  } finally {
    await within(10_000, page.close()).catch(() => {});
    pc.close();
  }
  console.log(`${name}: ${held} hold, ${failed.length} do not`);
  return failed;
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
const jobs = PARTS.flatMap((part) => BROWSERS.filter((name) => find(name)).flatMap((name) => SCREENS.map(([w, h]) => [part, name, w, h])));
const wrong = [];
// Three at a time: more would make each other's fingers late.
const next = async () => {
  for (let job = jobs.shift(); job; job = jobs.shift()) wrong.push(...(await run(...job, dir)));
};
await Promise.all([next(), next(), next()]);
await rm(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 }).catch(() => {});
for (const line of wrong.sort()) console.log(`  ${line}`);
process.exit(wrong.length ? 1 : 0);
