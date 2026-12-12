#!/usr/bin/env node
// Download the Beat This! ONNX models AutoMix2 runs on rten (AM2-D4) into
// models/beat-this/ (gitignored). The models are MIT-licensed conversions of
// the official Beat This! checkpoints (CPJKU), from danigb/beat-this-rs.
//
//   node scripts/automix2/fetch-models.mjs [--full]
//
// Always fetches the mel front end and the small beat model; --full also
// fetches the ~83 MB FP32 model from its release and checks its SHA-256.

import { createHash } from "node:crypto";
import { mkdir, readFile, writeFile, stat } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const repo = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const outDir = join(repo, "models", "beat-this");
const RAW = "https://raw.githubusercontent.com/danigb/beat-this-rs/v1.1.0/models";
const RELEASE = "https://github.com/danigb/beat-this-rs/releases/download/model-large";

async function exists(path) {
  try {
    return (await stat(path)).size > 0;
  } catch {
    return false;
  }
}

async function download(url) {
  const res = await fetch(url, { redirect: "follow" });
  if (!res.ok) throw new Error(`${url}: HTTP ${res.status}`);
  return Buffer.from(await res.arrayBuffer());
}

function sha256(buf) {
  return createHash("sha256").update(buf).digest("hex");
}

async function fetchTo(name, url, expectedSha) {
  const path = join(outDir, name);
  if (await exists(path)) {
    const have = sha256(await readFile(path));
    if (!expectedSha || have === expectedSha) {
      console.log(`${name}: present (${have.slice(0, 12)}…)`);
      return;
    }
  }
  const buf = await download(url);
  // A Git LFS pointer is text, not a model.
  if (buf.length < 1024 && buf.toString("utf8").startsWith("version https://git-lfs")) {
    throw new Error(`${name}: got a Git LFS pointer from ${url}`);
  }
  const got = sha256(buf);
  if (expectedSha && got !== expectedSha) {
    throw new Error(`${name}: SHA-256 ${got} does not match ${expectedSha}`);
  }
  await writeFile(path, buf);
  console.log(`${name}: ${(buf.length / 1e6).toFixed(1)} MB, sha256 ${got}`);
}

await mkdir(outDir, { recursive: true });
await fetchTo("mel_spectrogram.onnx", `${RAW}/mel_spectrogram.onnx`);
await fetchTo("beat_this_small.onnx", `${RAW}/beat_this_small.onnx`);
if (process.argv.includes("--full")) {
  const line = (await download(`${RELEASE}/beat_this.onnx.sha256`)).toString("utf8");
  const expected = line.trim().split(/\s+/)[0];
  await fetchTo("beat_this.onnx", `${RELEASE}/beat_this.onnx`, expected);
}
console.log(`models in ${outDir}`);
