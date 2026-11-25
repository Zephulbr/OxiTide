// Regenerates the lossy fixtures of the analysis end-to-end test (V2 M6 T43) under
// crates/oxitide-app/tests/fixtures/analysis.
//
//   node scripts/fixtures/make-analysis-fixtures.mjs
//
// Two 5 s MP3s with a LAME/Xing header (encoder delay and padding), so the test plays a
// file whose decoded length depends on the gapless trim. The FLAC and 48 kHz files of the
// same test are written by the test itself (`analysis/testing.rs`, a verbatim FLAC), so
// only these are committed. ffmpeg is needed to regenerate them, never to run the tests.
import { spawnSync, execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..", "..");
const outDir = join(root, "crates", "oxitide-app", "tests", "fixtures", "analysis");
const maxFileBytes = 40 * 1024;

const version = spawnSync("ffmpeg", ["-version"], { encoding: "utf8" });
if (version.error) {
  console.error("ffmpeg was not found. Install ffmpeg and put it on PATH, then run this script again.");
  process.exit(1);
}
const encoders = spawnSync("ffmpeg", ["-hide_banner", "-encoders"], { encoding: "utf8" });
if (!/^\s*[A-Z.]{6}\s+libmp3lame\b/m.test(`${encoders.stdout ?? ""}${encoders.stderr ?? ""}`)) {
  console.error("this ffmpeg is missing the libmp3lame encoder");
  process.exit(1);
}
console.log(`ffmpeg: ${version.stdout.split("\n")[0]}`);
mkdirSync(outDir, { recursive: true });

// The same shape as the test's own tone: a 0.2 s fade in and a 1.5 s fade out.
const tones = [
  { name: "a.mp3", frequency: 220 },
  { name: "b.mp3", frequency: 330 },
];
for (const tone of tones) {
  const target = join(outDir, tone.name);
  execFileSync(
    "ffmpeg",
    [
      "-hide_banner",
      "-loglevel",
      "error",
      "-y",
      "-f",
      "lavfi",
      "-i",
      `sine=frequency=${tone.frequency}:duration=5:sample_rate=44100,volume=0.35,afade=t=in:d=0.2,afade=t=out:st=3.5:d=1.5`,
      "-ac",
      "1",
      "-metadata",
      `title=Analysis fixture ${tone.name}`,
      "-metadata",
      "artist=OxiTide",
      "-metadata",
      `album=Analysis fixtures ${tone.name}`,
      "-c:a",
      "libmp3lame",
      "-b:a",
      "48k",
      target,
    ],
    { stdio: "inherit" },
  );
  // The Xing/Info frame and, after it, the LAME extension with the encoder delay and
  // padding. ffmpeg 9.1 names the encoder `Lavc…` there (older builds `LAME…`); the
  // extension's layout is LAME's either way.
  const head = readFileSync(target).subarray(0, 4096).toString("latin1");
  const info = Math.max(head.indexOf("Xing"), head.indexOf("Info"));
  const encoder = head.slice(info + 120, info + 400);
  if (info < 0 || !/LAME|Lavc|Lavf/.test(encoder)) {
    throw new Error(`${tone.name}: no Xing/Info frame with a LAME-style extension`);
  }
  const size = statSync(target).size;
  if (size > maxFileBytes) throw new Error(`${tone.name} is ${size} bytes, over ${maxFileBytes}`);
  console.log(`${tone.name.padEnd(8)} ${String(size).padStart(6)} bytes, Xing/Info + encoder tag present`);
}
