// Made-up covers for pc.mjs, as PNG files. Real pictures on purpose, like TIDAL's: a browser draws an SVG cover anew
// for every size and while it moves, which makes the page look slower than it is.

import { crc32, deflateSync } from "node:zlib";

export const hue = (n) => (n * 137.5) % 360;
/// Every fifth cover is a pale one: the hardest for text over it.
export const pale = (n) => n % 5 === 3;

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

const made = new Map();

/// Cover number `n`, `size` pixels square.
export function paint(n, size) {
  const key = `${n} ${size}`;
  const known = made.get(key);
  if (known) return known;
  const { from, to, shapes } = scene(n);
  const unit = 320 / size;
  const row = size * 3 + 1;
  const pixels = Buffer.alloc(row * size);
  for (let py = 0; py < size; py += 1) {
    for (let px = 0; px < size; px += 1) {
      const [x, y] = [(px + 0.5) * unit, (py + 0.5) * unit];
      const slope = (x + y) / 640;
      const color = [0, 1, 2].map((i) => from[i] + (to[i] - from[i]) * slope);
      for (const shape of shapes) {
        const cover = 0.62 * Math.min(1, Math.max(0, 0.5 - outside(shape, x, y) / unit));
        if (cover > 0) for (let i = 0; i < 3; i += 1) color[i] += (shape.fill[i] - color[i]) * cover;
      }
      pixels.set(color.map(Math.round), py * row + 1 + px * 3);
    }
  }
  const file = png(size, pixels);
  made.set(key, file);
  return file;
}
