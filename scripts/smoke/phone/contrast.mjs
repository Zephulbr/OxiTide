// Measures how readable the built phone page is, in the dark and in the light, with the covers that make it hardest:
// every text on a screen against the pixels that are really behind it (glass, blur and the room included).
//
//   npm --prefix ui run build
//   node scripts/smoke/phone/contrast.mjs [--room dark|light] [--cover colour|white|pale|black] [--all]
//
// A text needs 4.5 to 1, a large one (24px, or 18.66px bold) 3 to 1, as WCAG has it; what is disabled needs nothing.
// The songs of the queue that have been played are faded on purpose: 3 to 1. What scrolls under the glass at the
// bottom and shows between its pieces is not measured; the glass itself is, with a plain sleeve lying behind all of it:
// a white one in the dark, a black one in the light.
// Exit code 0 when all of them have it. --all prints the weakest text of every screen, not only what fails.
// Chromium only: Firefox's pictures are drawn without the blur behind the glass.

import { existsSync } from "node:fs";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { find, launch } from "./browsers.mjs";
import { createPc } from "./pc.mjs";

const args = process.argv.slice(2);
const option = (name) => (args.includes(name) ? args[args.indexOf(name) + 1] : null);
/// How often to skip on from the queue's first song to get there.
const COVERS = { colour: 0, white: 1, pale: 3, black: 4 };
const ROOMS = ["dark", "light"].filter((room) => !option("--room") || room === option("--room"));
const covers = Object.keys(COVERS).filter((name) => !option("--cover") || name === option("--cover"));
const [WIDTH, HEIGHT] = [385, 734];
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/// Runs in the page: every text that can be seen and is on top, with its colour and how far it is faded.
const TEXTS = `(() => {
  const found = [];
  const glass = [...document.querySelectorAll(".dock .glass")].filter((el) => getComputedStyle(el).visibility === "visible" && Number(getComputedStyle(el).opacity) > 0.5);
  const under = Math.min(innerHeight, ...glass.map((el) => el.getBoundingClientRect().top).filter((top) => top > 0));
  const fading = document.getAnimations().filter((one) => one.playState === "running" && Number.isFinite(one.effect.getComputedTiming().endTime) && one.effect.getKeyframes().some((frame) => "opacity" in frame)).map((one) => one.effect.target);
  const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  for (let node = walk.nextNode(); node; node = walk.nextNode()) {
    const text = node.data.trim();
    const el = node.parentElement;
    if (!text || el.closest(":disabled, [inert], [aria-hidden=true]")) continue;
    const range = document.createRange();
    range.selectNodeContents(node);
    const style = getComputedStyle(el);
    let shown = style.visibility === "visible" ? 1 : 0;
    let [left, right, top, bottom] = [0, innerWidth, 0, innerHeight];
    for (let up = el; up; up = up.parentElement) {
      const s = getComputedStyle(up);
      shown *= Number(s.opacity);
      if (s.overflowX !== "visible") {
        const r = up.getBoundingClientRect();
        [left, right, top, bottom] = [Math.max(left, r.left), Math.min(right, r.right), Math.max(top, r.top), Math.min(bottom, r.bottom)];
      }
    }
    // What is on its way in or out is measured once it is there.
    if (shown < 0.05 || fading.some((node) => node.contains(el))) continue;
    for (const r of range.getClientRects()) {
      const box = [Math.max(left, r.left), Math.max(top, r.top), Math.min(right, r.right), Math.min(bottom, r.bottom)];
      if (box[2] - box[0] < 6 || box[3] - box[1] < r.height * 0.8) continue;
      const onTop = [0.1, 0.5, 0.9].every((part) => {
        const hit = document.elementFromPoint(box[0] + (box[2] - box[0]) * part, (box[1] + box[3]) / 2);
        return hit && (hit === el || hit.contains(el) || el.contains(hit));
      });
      // Fading out on purpose: under a page's title, at the ends of the lyrics, and where the queue goes under its keys.
      const page = el.closest(".page, .sheet.over");
      const bar = page && !el.closest(".bar") && page.querySelector(".bar.past");
      if (!onTop || (page && box[3] > under) || (bar && box[1] < bar.getBoundingClientRect().bottom + 26)) continue;
      const lyrics = el.closest(".lyrics");
      if (lyrics) {
        const l = lyrics.getBoundingClientRect();
        if (box[1] < l.top + l.height * 0.1 || box[3] > l.top + l.height * 0.84) continue;
      }
      const queue = !lyrics && el.closest(".player .scroller");
      if (queue && box[3] > queue.getBoundingClientRect().bottom - 100) continue;
      found.push({ text: text.slice(0, 40), box, color: style.color, shown, size: parseFloat(style.fontSize), weight: Number(style.fontWeight), played: !!el.closest(".played"), where: el.className || el.tagName });
    }
  }
  return found;
})()`;

/// Runs in the page, on a picture of it without its texts: the tenth of the pixels behind each that is worst for it.
const BEHIND = (picture, texts) => `(async () => {
  const image = new Image();
  image.src = "data:image/png;base64,${picture}";
  await image.decode();
  const canvas = document.createElement("canvas");
  canvas.width = image.naturalWidth;
  canvas.height = image.naturalHeight;
  const pen = canvas.getContext("2d", { willReadFrequently: true });
  pen.drawImage(image, 0, 0);
  const scale = image.naturalWidth / innerWidth;
  const paint = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  paint.canvas.width = paint.canvas.height = 1;
  const rgba = (color) => {
    paint.clearRect(0, 0, 1, 1);
    paint.fillStyle = color;
    paint.fillRect(0, 0, 1, 1);
    const [r, g, b, a] = paint.getImageData(0, 0, 1, 1).data;
    return [r, g, b, a / 255];
  };
  const light = (c) => {
    const [r, g, b] = c.map((v) => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4));
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  return ${JSON.stringify(texts)}.map((text) => {
    const [x, y, right, bottom] = text.box.map((v) => Math.round(v * scale));
    const { data } = pen.getImageData(x, y, Math.max(1, right - x), Math.max(1, bottom - y));
    const [r, g, b, a] = rgba(text.color);
    const ratios = [];
    for (let i = 0; i < data.length; i += 4 * 7) {
      const under = [data[i], data[i + 1], data[i + 2]];
      const seen = [r, g, b].map((v, k) => v * a * text.shown + under[k] * (1 - a * text.shown));
      const [one, two] = [light(seen), light(under)];
      ratios.push((Math.max(one, two) + 0.05) / (Math.min(one, two) + 0.05));
    }
    ratios.sort((m, n) => m - n);
    return ratios[Math.floor(ratios.length * 0.1)];
  });
})()`;

const HIDE = `(() => {
  const style = document.createElement("style");
  style.id = "no-texts";
  style.textContent = "*, *::before, *::after { color: transparent !important; transition: none !important; animation-play-state: paused !important; } svg { visibility: hidden !important; }";
  document.head.append(style);
  return new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => done(1))));
})()`;

async function look(room, cover, dir) {
  const pc = createPc({ local: true });
  const port = await pc.listen();
  const page = await launch("chromium", dir, { width: WIDTH, height: HEIGHT, light: room === "light", still: true });
  const weak = [];
  const spot = (selector) =>
    page.eval(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return null; const r = el.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
  const tap = async (selector) => {
    let at = null;
    for (const end = Date.now() + 4000; !at && Date.now() < end; at = await spot(selector)) await sleep(50);
    if (!at) throw new Error(`${room} ${cover}: there is no ${selector}`);
    await page.tap(at);
  };
  const go = (hash) => page.eval(`(location.hash = ${JSON.stringify(hash)}, scrollTo(0, 0), 1)`);
  /// One screen: what is weakest on it, and whatever is too weak.
  const screen = async (name, least = 5) => {
    const file = path.join(dir, `${room}-${cover}.png`);
    const texts = await page.eval(TEXTS);
    await page.eval(HIDE);
    await page.shot(file);
    const ratios = await page.eval(BEHIND((await readFile(file)).toString("base64"), texts));
    await page.eval(`document.getElementById("no-texts").remove()`);
    const rows = texts.map((text, i) => ({ ...text, ratio: ratios[i], needs: text.played || text.size >= 24 || (text.size >= 18.66 && text.weight >= 700) ? 3 : 4.5 }));
    if (rows.length < least) throw new Error(`${room} ${cover} ${name}: only ${rows.length} texts were found`);
    rows.sort((a, b) => a.ratio / a.needs - b.ratio / b.needs);
    const say = (row) => `${room} ${cover} ${name}: ${row.ratio.toFixed(2)} of ${row.needs}  “${row.text}” (${row.where})`;
    if (args.includes("--all")) console.log(say(rows[0]));
    weak.push(...rows.filter((row) => row.ratio < row.needs).map(say));
    return rows.length;
  };
  const sleeve = (there) =>
    page.eval(
      there
        ? `(document.querySelector(".dock").before(Object.assign(document.createElement("div"), { id: "sleeve", style: "position: fixed; inset: 0; z-index: 14; background: ${room === "dark" ? "#fafaf8" : "#060606"}" })), 1)`
        : `(document.getElementById("sleeve").remove(), 1)`,
    );
  let seen = 0;
  try {
    await page.goto(`http://127.0.0.1:${port}/remote`);
    await sleep(1500);
    for (let i = 0; i < COVERS[cover]; i += 1) {
      await tap(".small .play + .key");
      await sleep(200);
    }
    // The room and the accent glide to the new cover.
    await sleep(1700);
    seen += await screen("Home");
    for (const [name, hash] of [["Explore", "#/explore"], ["Library", "#/library"], ["Tracks", "#/local/tracks"], ["Album", "#/album/104"]]) {
      await go(hash);
      await sleep(900);
      seen += await screen(name);
      if (name === "Explore" || name === "Library") {
        await sleeve(true);
        await sleep(100);
        seen += await screen(`${name}, the glass over a sleeve`, 3);
        await sleeve(false);
      }
    }
    await page.eval("scrollTo(0, 300)");
    await sleep(700);
    seen += await screen("Album, scrolled");
    await page.eval("scrollTo(0, 0)");
    await sleep(500);
    await tap(".small .words");
    await sleep(900);
    seen += await screen("Player");
    await tap(".player header .where");
    await sleep(700);
    seen += await screen("Sheet");
    await page.eval("history.back()");
    await sleep(500);
    await tap(".player .next");
    await sleep(800);
    seen += await screen("Queue");
    await tap(".player .seg button:last-child");
    await sleep(800);
    seen += await screen("Lyrics");
  } finally {
    await page.close();
    pc.close();
  }
  return { seen, weak };
}

if (!find("chromium")) {
  console.error("No Chrome, Edge or Brave was found. PHONE_CHROMIUM can name one.");
  process.exit(2);
}
if (!existsSync(new URL("../../../ui/dist/remote.html", import.meta.url))) {
  console.error("The phone page is not built. Run: npm --prefix ui run build");
  process.exit(2);
}
const dir = await mkdtemp(path.join(os.tmpdir(), "phone-contrast-"));
let bad = 0;
try {
  const runs = ROOMS.flatMap((room) => covers.map((cover) => [room, cover]));
  // Four at a time: it takes under a minute, and nothing here depends on a finger being on time.
  const work = async () => {
    for (let next = runs.shift(); next; next = runs.shift()) {
      // A headless browser dies now and then under this many pictures: such a run is done once more, and said.
      const { seen, weak } = await look(...next, dir).catch((e) => {
        console.log(`${next.join(" ")}: once more (${e.message})`);
        return look(...next, dir);
      });
      bad += weak.length;
      console.log(`${next.join(" ")}: ${seen} texts, ${weak.length} too weak${weak.map((line) => `\n  ${line}`).join("")}`);
    }
  };
  await Promise.all([work(), work(), work(), work()]);
} finally {
  await rm(dir, { recursive: true, force: true, maxRetries: 8, retryDelay: 250 }).catch(() => {});
}
process.exit(bad ? 1 : 0);
