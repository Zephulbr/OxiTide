// Made-up covers for pc.mjs, as PNG files. Real pictures on purpose, like TIDAL's: a browser draws an SVG cover anew
// for every size and while it moves, which makes the page look slower than it is.

import { crc32, deflateSync } from "node:zlib";

export const hue = (n) => (n * 137.5) % 360;
/// Plain sleeves with a small mark on them: white is the hardest for the dark look, black for the light look.
export const WHITE = 900;
export const BLACK = 901;
export const plain = (n) => n === WHITE || n === BLACK;
/// Every fifth cover is a pale one.
const pale = (n) => n % 5 === 3;

/// 0 to 255 each.
export function rgb(h, s, l) {
  const a = (s / 100) * Math.min(l / 100, 1 - l / 100);
  const at = (n) => {
    const k = (n + (((h % 360) + 360) % 360) / 30) % 12;
    return Math.round(255 * (l / 100 - a * Math.max(-1, Math.min(k - 3, 9 - k, 1))));
  };
  return [at(0), at(8), at(4)];
}

/// Shapes on a slope from one colour to another, in a square of 320.
function scene(n) {
  if (plain(n)) {
    const [paper, ink] = n === WHITE ? [[250, 249, 247], [24, 23, 22]] : [[9, 9, 10], [150, 148, 145]];
    return { from: paper, to: paper, shapes: [{ fill: ink, x: 160, y: 140, r: 30 }, { fill: ink, x: 160, y: 222, w: 44, t: 12, turn: 0 }] };
  }
  const h = hue(n);
  const light = pale(n) ? 78 : 30 + ((n * 13) % 26);
  const at = (x) => (n * 71 + x * 131) % 320;
  const shapes = Array.from({ length: 5 }, (_, i) => {
    const fill = rgb(h + 40 * i, 70, Math.min(92, light + 10 + i * 6));
    if (i % 2 === 0) return { fill, x: at(i), y: at(i + 5), r: 46 + i * 17 };
    const [w, t] = [90 + i * 26, 200 - i * 20];
    return { fill, x: at(i) - 60 + w / 2, y: at(i + 9) - 60 + t / 2, w: w / 2, t: t / 2, turn: (((n * 29 + i * 40) % 90) * Math.PI) / 180 };
  });
  return { from: rgb(h, 60, light), to: rgb(h + 70, 65, Math.max(10, light - 22)), shapes };
}

/// How far (x, y) is outside a shape, in its own units; negative inside.
function outside(shape, x, y) {
  if (shape.r) return Math.hypot(x - shape.x, y - shape.y) - shape.r;
  const [cos, sin] = [Math.cos(-shape.turn), Math.sin(-shape.turn)];
  const [dx, dy] = [x - 160, y - 160];
  const u = Math.abs(dx * cos - dy * sin + 160 - shape.x) - shape.w + 14;
  const v = Math.abs(dx * sin + dy * cos + 160 - shape.y) - shape.t + 14;
  return Math.hypot(Math.max(u, 0), Math.max(v, 0)) + Math.min(Math.max(u, v), 0) - 14;
}

function chunk(type, data) {
  const out = Buffer.alloc(data.length + 12);
  out.writeUInt32BE(data.length, 0);
  out.write(type, 4, "latin1");
  data.copy(out, 8);
  out.writeUInt32BE(crc32(out.subarray(4, data.length + 8)), data.length + 8);
  return out;
}

function png(size, pixels) {
  const head = Buffer.alloc(13);
  head.writeUInt32BE(size, 0);
  head.writeUInt32BE(size, 4);
  head.set([8, 2, 0, 0, 0], 8);
  const signature = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  return Buffer.concat([signature, chunk("IHDR", head), chunk("IDAT", deflateSync(pixels, { level: 6 })), chunk("IEND", Buffer.alloc(0))]);
}

/// The colours of cover number `n`, `size` pixels square, row by row.
function colors(n, size) {
  const { from, to, shapes } = scene(n);
  const unit = 320 / size;
  return Array.from({ length: size * size }, (_, at) => {
    const [x, y] = [((at % size) + 0.5) * unit, (Math.floor(at / size) + 0.5) * unit];
    const slope = (x + y) / 640;
    const color = [0, 1, 2].map((i) => from[i] + (to[i] - from[i]) * slope);
    for (const shape of shapes) {
      const cover = 0.62 * Math.min(1, Math.max(0, 0.5 - outside(shape, x, y) / unit));
      if (cover > 0) for (let i = 0; i < 3; i += 1) color[i] += (shape.fill[i] - color[i]) * cover;
    }
    return color.map(Math.round);
  });
}

const once = (make) => {
  const made = new Map();
  return (...args) => {
    const key = args.join(" ");
    if (!made.has(key)) made.set(key, make(...args));
    return made.get(key);
  };
};

/// Cover number `n` as a file, `size` pixels square.
export const paint = once((n, size) => {
  const row = size * 3 + 1;
  const pixels = Buffer.alloc(row * size);
  colors(n, size).forEach((color, at) => pixels.set(color, Math.floor(at / size) * row + 1 + (at % size) * 3));
  return png(size, pixels);
});

/// How bright a colour is, from 0 to 1 (WCAG's luminance).
export function luminance(color) {
  const [r, g, b] = color.map((v) => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/// What the PC finds in a cover beside its colours, measured as it does (`palette.rs`): the mean of the softened
/// picture, and how bright its hardest end is under the room's veil: the brightest tenth in the dark, the darkest
/// tenth in the light.
export const measure = once((n, dark) => {
  const size = 48;
  const sharp = colors(n, size);
  const soft = sharp.map((_, at) => {
    const [x, y] = [at % size, Math.floor(at / size)];
    const sum = [0, 0, 0, 0];
    for (let v = Math.max(0, y - 6); v <= Math.min(size - 1, y + 6); v += 1) {
      for (let u = Math.max(0, x - 6); u <= Math.min(size - 1, x + 6); u += 1) {
        for (let i = 0; i < 3; i += 1) sum[i] += sharp[v * size + u][i];
        sum[3] += 1;
      }
    }
    return sum.slice(0, 3).map((v) => v / sum[3]);
  });
  const [veil, share] = dark ? [[0x17, 0x12, 0x0e], 0.55] : [[0xf6, 0xf1, 0xea], 0.84];
  const lit = soft.map((color) => luminance(color.map((v, i) => v * (1 - share) + veil[i] * share))).sort((a, b) => a - b);
  return {
    mean: [0, 1, 2].map((i) => Math.round(soft.reduce((sum, color) => sum + color[i], 0) / soft.length)),
    ceiling: lit[Math.floor(lit.length * (dark ? 0.9 : 0.1))],
  };
});
