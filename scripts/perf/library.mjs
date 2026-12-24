// The generated music library of the Local perf scenarios (V2-D42, docs/agents/perf.md):
// real FLAC and MP3 files with tags and covers, written without any other tool. The same
// size always gives the same files. Never the owner's music.
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, rmSync, statfsSync, writeFileSync } from "node:fs";
import { availableParallelism } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { deflateSync } from "node:zlib";
import { isMainThread, parentPort, Worker, workerData } from "node:worker_threads";

/// Raise it with any change to the files: a library of another version is made anew.
export const LIBRARY_VERSION = 1;
export const TRACKS_PER_ALBUM = 12;
/// Every tenth file is an MP3 (V2-D42: 90 % FLAC, 10 % MP3).
export const MP3_EVERY = 10;
/// Roughly what a track takes, covers included, for the free-space check.
const BYTES_PER_TRACK = 200_000;

const RATE = 44_100;
const BLOCK = 4096;
/// 54 blocks: 5.02 s.
export const FLAC_BLOCKS = 54;
const POOL = 256;

/// A small seeded generator (mulberry32): the library is the same on every machine.
export function random(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4_294_967_296;
  };
}

function crcTable(bits, poly) {
  const top = 2 ** (bits - 1);
  const mask = 2 ** bits - 1;
  return Array.from({ length: 256 }, (_, i) => {
    let crc = i << (bits - 8);
    for (let b = 0; b < 8; b++) crc = crc & top ? ((crc << 1) ^ poly) & mask : (crc << 1) & mask;
    return crc;
  });
}
const CRC8 = crcTable(8, 0x07);
const CRC16 = crcTable(16, 0x8005);
const crc8 = (bytes) => bytes.reduce((crc, b) => CRC8[crc ^ b], 0);
function crc16(...parts) {
  let crc = 0;
  for (const bytes of parts) {
    for (let i = 0; i < bytes.length; i++) crc = ((crc << 8) & 0xffff) ^ CRC16[(crc >> 8) ^ bytes[i]];
  }
  return crc;
}

/// One block of very quiet stereo noise: its samples and its two encoded subframes (fixed
/// predictor of order 0, Rice parameter 0: a sample of 0 takes one bit, of -1 two, of 1 three).
function makeBlock(rand) {
  const pcm = Buffer.alloc(BLOCK * 4);
  const body = Buffer.alloc(BLOCK);
  let bit = 0;
  const put = (value, count) => {
    for (let i = count - 1; i >= 0; i--, bit++) {
      if ((value >> i) & 1) body[bit >> 3] |= 0x80 >> (bit & 7);
    }
  };
  for (let channel = 0; channel < 2; channel++) {
    put(0b0_001000_0, 8); // subframe: fixed predictor, order 0, no wasted bits
    put(0b00_0000_0000, 10); // residual: 4-bit Rice parameters, one partition, parameter 0
    for (let i = 0; i < BLOCK; i++) {
      const r = rand();
      const sample = r < 0.75 ? 0 : r < 0.875 ? 1 : -1;
      pcm.writeInt16LE(sample, (i * 2 + channel) * 2);
      const folded = sample >= 0 ? sample * 2 : -sample * 2 - 1;
      put(1, folded + 1);
    }
  }
  return { pcm, body: Buffer.from(body.subarray(0, Math.ceil(bit / 8))) };
}

function utf8Number(n) {
  if (n < 0x80) return [n];
  return [0xc0 | (n >> 6), 0x80 | (n & 0x3f)];
}

function metadataBlock(type, data, last = false) {
  const head = Buffer.alloc(4);
  head.writeUInt32BE(data.length);
  head[0] = type | (last ? 0x80 : 0);
  return Buffer.concat([head, data]);
}

function vorbisComment(tags) {
  const text = (value) => {
    const bytes = Buffer.from(value, "utf8");
    const length = Buffer.alloc(4);
    length.writeUInt32LE(bytes.length);
    return Buffer.concat([length, bytes]);
  };
  const entries = Object.entries(tags).map(([key, value]) => text(`${key}=${value}`));
  const count = Buffer.alloc(4);
  count.writeUInt32LE(entries.length);
  return Buffer.concat([text("oxitide perf library"), count, ...entries]);
}

function flacPicture(png) {
  const mime = Buffer.from("image/png");
  const head = Buffer.alloc(8);
  head.writeUInt32BE(3, 0); // front cover
  head.writeUInt32BE(mime.length, 4);
  const rest = Buffer.alloc(24);
  rest.writeUInt32BE(0, 0); // no description
  rest.writeUInt32BE(COVER_SIDE, 4);
  rest.writeUInt32BE(COVER_SIDE, 8);
  rest.writeUInt32BE(24, 12);
  rest.writeUInt32BE(png.length, 20);
  return Buffer.concat([head, mime, rest, png]);
}

let pool = null;
const blocks = () => (pool ??= Array.from({ length: POOL }, (_, i) => makeBlock(random(9_000 + i))));

/// A FLAC of `FLAC_BLOCKS` blocks drawn from the pool, so every track's audio, and with it
/// its STREAMINFO MD5 (the app's track id), is its own.
export function flacFile(seed, tags, cover = null) {
  const rand = random(seed);
  const chosen = Array.from({ length: FLAC_BLOCKS }, () => blocks()[Math.floor(rand() * POOL)]);
  const md5 = createHash("md5");
  const frames = [];
  chosen.forEach(({ pcm, body }, n) => {
    md5.update(pcm);
    // Fixed blocking, 4096 samples, 44.1 kHz, two channels, 16 bits.
    const head = [0xff, 0xf8, 0xc9, 0x18, ...utf8Number(n)];
    head.push(crc8(head));
    const crc = crc16(head, body);
    frames.push(Buffer.from(head), body, Buffer.from([crc >> 8, crc & 0xff]));
  });
  const info = Buffer.alloc(34);
  info.writeUInt16BE(BLOCK, 0);
  info.writeUInt16BE(BLOCK, 2);
  // 20 bits rate, 3 bits channels - 1, 5 bits bits - 1, 36 bits samples.
  info.writeUInt32BE(((RATE << 12) | (1 << 9) | (15 << 4)) >>> 0, 10);
  info.writeUInt32BE(FLAC_BLOCKS * BLOCK, 14);
  md5.digest().copy(info, 18);
  return Buffer.concat([
    Buffer.from("fLaC"),
    metadataBlock(0, info),
    metadataBlock(4, vorbisComment(tags)),
    ...(cover ? [metadataBlock(6, flacPicture(cover))] : []),
    metadataBlock(1, Buffer.alloc(1024), true),
    ...frames,
  ]);
}

const ID3_KEYS = { TITLE: "TIT2", ARTIST: "TPE1", ALBUMARTIST: "TPE2", ALBUM: "TALB", TRACKNUMBER: "TRCK", DISCNUMBER: "TPOS", DATE: "TDRC", GENRE: "TCON", COMPILATION: "TCMP" };

function id3(tags, cover) {
  const syncsafe = (n) => Buffer.from([(n >> 21) & 127, (n >> 14) & 127, (n >> 7) & 127, n & 127]);
  const frame = (id, data) => Buffer.concat([Buffer.from(id), syncsafe(data.length), Buffer.alloc(2), data]);
  const frames = Object.entries(tags).map(([key, value]) =>
    frame(ID3_KEYS[key], Buffer.concat([Buffer.from([3]), Buffer.from(String(value), "utf8")])),
  );
  if (cover) frames.push(frame("APIC", Buffer.concat([Buffer.from("\x03image/png\0\x03\0", "latin1"), cover])));
  const body = Buffer.concat(frames);
  return Buffer.concat([Buffer.from("ID3\x04\0\0", "latin1"), syncsafe(body.length), body]);
}

/// 192 frames of MPEG-1 Layer III at 128 kbit/s: 5.02 s of silence. An empty side info leaves
/// the rest of a frame unused by the decoder; random bytes there make each file its own (the
/// app hashes an MP3's packets for its id).
export function mp3File(seed, tags, cover = null) {
  const rand = random(seed);
  const frames = Array.from({ length: 192 }, () => {
    const frame = Buffer.alloc(417);
    frame.writeUInt32BE(0xfffb9000);
    for (let i = 4 + 32; i < frame.length; i++) frame[i] = Math.floor(rand() * 255); // never a sync word
    return frame;
  });
  return Buffer.concat([id3(tags, cover), ...frames]);
}

const COVER_SIDE = 1000;
const PNG_CRC = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
function pngChunk(type, data) {
  const body = Buffer.concat([Buffer.from(type), data]);
  let crc = 0xffffffff;
  for (const byte of body) crc = PNG_CRC[(crc ^ byte) & 0xff] ^ (crc >>> 8);
  const out = Buffer.alloc(body.length + 8);
  out.writeUInt32BE(data.length, 0);
  body.copy(out, 4);
  out.writeUInt32BE((crc ^ 0xffffffff) >>> 0, body.length + 4);
  return out;
}

/// A 1000 x 1000 cover of about `bytes`: colour bands with a strip of noise, which does not
/// compress and so sets the size.
export function coverFile(seed, bytes) {
  const rand = random(seed);
  const row = 1 + COVER_SIDE * 3;
  const raw = Buffer.alloc(row * COVER_SIDE);
  const colours = Array.from({ length: 8 }, () => [rand() * 255, rand() * 255, rand() * 255].map(Math.floor));
  const noisy = Math.min(COVER_SIDE, Math.floor(bytes / COVER_SIDE / 3));
  for (let y = 0; y < COVER_SIDE; y++) {
    const colour = colours[Math.floor((y * colours.length) / COVER_SIDE)];
    let at = y * row + 1;
    for (let x = 0; x < COVER_SIDE; x++) {
      for (let c = 0; c < 3; c++) raw[at++] = x < noisy ? Math.floor(rand() * 256) : colour[c];
    }
  }
  const head = Buffer.alloc(13);
  head.writeUInt32BE(COVER_SIDE, 0);
  head.writeUInt32BE(COVER_SIDE, 4);
  head[8] = 8;
  head[9] = 2; // RGB
  return Buffer.concat([
    Buffer.from("\x89PNG\r\n\x1a\n", "latin1"),
    pngChunk("IHDR", head),
    pngChunk("IDAT", deflateSync(raw, { level: 1 })),
    pngChunk("IEND", Buffer.alloc(0)),
  ]);
}

const WORDS =
  "Amber Harbor Velvet Northern Glass Paper Silver Midnight Orchard Signal Hollow River Copper Static Lantern Winter Distant Echo Garden Marble Neon Quiet Ember Tidal Violet Atlas Café Müller Ánima Señal Łódź Smörgås The A Of And In Love Night Day Light Fire Rain Blue Gold Stone Road Heart Dream Shadow Wave Machine Theory Island Summer Ocean Ghost Mirror".split(" ");
const GENRES = ["Rock", "Jazz", "Electronic", "Ambient", "Folk", "Classical", "Hip-Hop", "Pop", "Metal", "Soul"];

const phrase = (rand, most) =>
  Array.from({ length: 1 + Math.floor(rand() * most) }, () => WORDS[Math.floor(rand() * WORDS.length)]).join(" ");

/// Album `index` of a library: its folder, its tags and where its cover is. One in 15 is a
/// compilation, one in 20 has two discs in folders of their own, one in four carries its
/// cover (300 to 800 KB) in every file, and three in ten have one in the folder.
export function albumPlan(index, tracks) {
  const rand = random(500_000 + index);
  const compilation = index % 15 === 7;
  const artist = compilation ? "Various Artists" : phrase(random(1_000 + Math.floor(rand() * 450)), 3);
  const title = `${phrase(rand, 4)} ${index}`;
  const year = 1960 + Math.floor(rand() * 66);
  const discs = index % 20 === 3 ? 2 : 1;
  const place = rand();
  const cover = place < 0.25 ? "embedded" : place < 0.55 ? "folder" : null;
  const count = Math.min(TRACKS_PER_ALBUM, tracks - index * TRACKS_PER_ALBUM);
  const genre = GENRES[Math.floor(rand() * GENRES.length)];
  return {
    folder: [artist, `${year} - ${title}`],
    cover,
    coverBytes: 300_000 + Math.floor(rand() * 500_000),
    tracks: Array.from({ length: count }, (_, i) => {
      const number = index * TRACKS_PER_ALBUM + i;
      const disc = discs === 1 ? 1 : 1 + Math.floor((i * discs) / count);
      const name = phrase(rand, 5);
      const kind = number % MP3_EVERY === MP3_EVERY - 1 ? "mp3" : "flac";
      return {
        number,
        kind,
        path: [...(discs > 1 ? [`CD${disc}`] : []), `${String(i + 1).padStart(2, "0")} - ${name}.${kind}`],
        tags: {
          TITLE: name,
          ARTIST: compilation ? phrase(random(1_000 + Math.floor(rand() * 450)), 3) : artist,
          ALBUMARTIST: artist,
          ALBUM: title,
          TRACKNUMBER: String(i + 1),
          DISCNUMBER: String(disc),
          DATE: String(year),
          GENRE: genre,
          ...(compilation ? { COMPILATION: "1" } : {}),
        },
      };
    }),
  };
}

export const albumCount = (tracks) => Math.ceil(tracks / TRACKS_PER_ALBUM);

function writeAlbum(dir, index, tracks) {
  const album = albumPlan(index, tracks);
  const folder = join(dir, ...album.folder);
  const cover = album.cover ? coverFile(700_000 + index, album.coverBytes) : null;
  mkdirSync(folder, { recursive: true });
  if (album.cover === "folder") writeFileSync(join(folder, "cover.png"), cover);
  const embedded = album.cover === "embedded" ? cover : null;
  for (const track of album.tracks) {
    const file = join(folder, ...track.path);
    if (track.path.length > 1) mkdirSync(dirname(file), { recursive: true });
    const make = track.kind === "mp3" ? mp3File : flacFile;
    writeFileSync(file, make(2_000_000 + track.number, track.tags, embedded));
  }
}

/// What a finished library says about itself, in a file beside its folder. A library without
/// one was not finished and is written again.
const stampPath = (dir) => `${dir}.json`;
function finished(dir, tracks) {
  try {
    const stamp = JSON.parse(readFileSync(stampPath(dir), "utf8"));
    return stamp.version === LIBRARY_VERSION && stamp.tracks === tracks && existsSync(dir);
  } catch {
    return false;
  }
}

/// Makes the library of `tracks` files in `dir` unless it is there already. `dir` is the
/// harness's own folder; a library of another version in it is removed first.
export async function ensureLibrary(dir, tracks, log = console.error) {
  if (finished(dir, tracks)) return { made: false };
  if (existsSync(dir)) {
    // Only what this script made: its stamp, or the note it leaves while it writes.
    if (!existsSync(stampPath(dir))) throw new Error(`${dir} is not a generated library; move it away first`);
    rmSync(dir, { recursive: true });
  }
  mkdirSync(dirname(dir), { recursive: true });
  const free = statfsSync(dirname(dir));
  const need = tracks * BYTES_PER_TRACK * 1.1;
  if (free.bavail * free.bsize < need) {
    throw new Error(`the library of ${tracks} tracks needs ${(need / 1e9).toFixed(1)} GB in ${dirname(dir)}`);
  }
  writeFileSync(stampPath(dir), JSON.stringify({ version: LIBRARY_VERSION, unfinished: true }));
  mkdirSync(dir);
  const albums = albumCount(tracks);
  const workers = Math.max(1, Math.min(8, availableParallelism() - 2, albums));
  log(`making a library of ${tracks} tracks (about ${((tracks * BYTES_PER_TRACK) / 1e9).toFixed(1)} GB) in ${dir}`);
  const started = Date.now();
  await Promise.all(
    Array.from({ length: workers }, (_, first) =>
      new Promise((resolve, reject) => {
        const worker = new Worker(fileURLToPath(import.meta.url), { workerData: { dir, tracks, first, step: workers, albums } });
        worker.on("error", reject);
        worker.on("exit", (code) => (code === 0 ? resolve() : reject(new Error(`a library worker ended with ${code}`))));
      }),
    ),
  );
  writeFileSync(stampPath(dir), JSON.stringify({ version: LIBRARY_VERSION, tracks }));
  log(`made in ${Math.round((Date.now() - started) / 1000)} s`);
  return { made: true };
}

if (!isMainThread && workerData?.dir) {
  const { dir, tracks, first, step, albums } = workerData;
  for (let index = first; index < albums; index += step) writeAlbum(dir, index, tracks);
  parentPort.close();
}
