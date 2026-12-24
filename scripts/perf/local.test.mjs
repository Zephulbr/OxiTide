// node --test scripts/perf/local.test.mjs
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";
import { inflateSync } from "node:zlib";
import { aggregate, evaluate, metricsFor } from "./check.mjs";
import { albumCount, albumPlan, coverFile, ensureLibrary, FLAC_BLOCKS, flacFile, mp3File, MP3_EVERY } from "./library.mjs";
import { albumRun, configText, LOCAL_SCENARIOS, localPlan, scanMetrics, withTidal } from "./local.mjs";

const budgets = JSON.parse(readFileSync(new URL("./budgets.json", import.meta.url), "utf8"));
const temp = mkdtempSync(join(tmpdir(), "oxitide-perf-local-"));
after(() => rmSync(temp, { recursive: true, force: true }));

const TAGS = { TITLE: "Señal", ARTIST: "A", ALBUMARTIST: "A", ALBUM: "B", TRACKNUMBER: "1", DISCNUMBER: "1", DATE: "1999", GENRE: "Jazz" };

/// Decodes what `flacFile` writes, by the format's own rules, and checks both checksums.
function decodeFlac(file) {
  assert.equal(file.toString("latin1", 0, 4), "fLaC");
  const blocks = {};
  let at = 4;
  for (let last = false; !last; ) {
    last = (file[at] & 0x80) !== 0;
    const length = file.readUIntBE(at + 1, 3);
    blocks[file[at] & 0x7f] = file.subarray(at + 4, at + 4 + length);
    at += 4 + length;
  }
  const crc = (bytes, bits, poly) => {
    let value = 0;
    for (const byte of bytes) {
      value ^= byte << (bits - 8);
      for (let i = 0; i < 8; i++) value = ((value << 1) ^ (value & (1 << (bits - 1)) ? poly : 0)) & (2 ** bits - 1);
    }
    return value;
  };
  const pcm = [];
  for (let frame = 0; at < file.length; frame++) {
    const start = at;
    assert.deepEqual([...file.subarray(at, at + 5)], [0xff, 0xf8, 0xc9, 0x18, frame]);
    assert.equal(file[at + 5], crc(file.subarray(at, at + 5), 8, 0x07));
    let bit = (at + 6) * 8;
    const read = (count) => {
      let value = 0;
      for (; count > 0; count--, bit++) value = value * 2 + ((file[bit >> 3] >> (7 - (bit & 7))) & 1);
      return value;
    };
    const channels = [0, 1].map(() => {
      assert.equal(read(8), 0b00010000);
      assert.equal(read(10), 0);
      return Array.from({ length: 4096 }, () => {
        let folded = 0;
        while (read(1) === 0) folded += 1;
        return folded % 2 === 0 ? folded / 2 : -(folded + 1) / 2;
      });
    });
    at = Math.ceil(bit / 8);
    assert.equal(file.readUInt16BE(at), crc(file.subarray(start, at), 16, 0x8005));
    at += 2;
    const out = Buffer.alloc(4096 * 4);
    channels.forEach((samples, c) => samples.forEach((s, i) => out.writeInt16LE(s, (i * 2 + c) * 2)));
    pcm.push(out);
  }
  return { info: blocks[0], picture: blocks[6], pcm: Buffer.concat(pcm) };
}

test("a generated FLAC decodes to the audio its checksum names", () => {
  const cover = coverFile(1, 300_000);
  const { info, picture, pcm } = decodeFlac(flacFile(7, TAGS, cover));
  assert.equal(info.readUInt32BE(10) >>> 12, 44_100);
  assert.equal(info.readUInt32BE(14), FLAC_BLOCKS * 4096);
  assert.equal(pcm.length, FLAC_BLOCKS * 4096 * 4);
  assert.deepEqual(info.subarray(18), createHash("md5").update(pcm).digest());
  assert.deepEqual(picture.subarray(-cover.length), cover);
});

test("every track is its own audio, and the same one each time", () => {
  assert.deepEqual(flacFile(7, TAGS), flacFile(7, TAGS));
  const md5s = Array.from({ length: 50 }, (_, seed) => decodeInfo(flacFile(seed, TAGS)));
  assert.equal(new Set(md5s).size, 50);
  assert.notDeepEqual(mp3File(1, TAGS), mp3File(2, TAGS));
});
const decodeInfo = (file) => file.toString("hex", 26, 42);

test("a generated MP3 is whole frames after its tags", () => {
  const file = mp3File(3, TAGS);
  const size = [6, 7, 8, 9].reduce((n, i) => n * 128 + file[i], 0);
  const audio = file.subarray(10 + size);
  assert.equal(audio.length, 192 * 417);
  for (let at = 0; at < audio.length; at += 417) assert.equal(audio.readUInt32BE(at), 0xfffb9000);
});

test("a cover is a PNG of about the size asked for", () => {
  for (const bytes of [300_000, 800_000]) {
    const png = coverFile(bytes, bytes);
    assert.ok(Math.abs(png.length - bytes) < bytes * 0.1, `${png.length}`);
    const length = png.readUInt32BE(33);
    assert.equal(inflateSync(png.subarray(41, 41 + length)).length, 1000 * 3001);
  }
});

test("a library has the design's mix, and every track once", () => {
  const plans = Array.from({ length: albumCount(20_000) }, (_, i) => albumPlan(i, 20_000));
  const tracks = plans.flatMap((plan) => plan.tracks.map((t) => ({ ...t, at: [...plan.folder, ...t.path].join("/") })));
  assert.equal(tracks.length, 20_000);
  assert.equal(new Set(tracks.map((t) => t.at)).size, 20_000);
  assert.equal(tracks.filter((t) => t.kind === "mp3").length, 20_000 / MP3_EVERY);
  const share = (kind) => plans.filter((p) => p.cover === kind).length / plans.length;
  assert.ok(share("embedded") > 0.2 && share("embedded") < 0.3);
  assert.ok(share("folder") > 0.25 && share("folder") < 0.35);
  assert.ok(plans.some((p) => p.folder[0] === "Various Artists"));
  assert.ok(plans.some((p) => p.tracks.some((t) => t.path.length === 2)));
  // Windows refuses these in a name.
  assert.ok(tracks.every((t) => !/[<>:"\\|?*]|[. ]\//.test(t.at)));
});

test("a library is made once, and nothing else is ever removed", async () => {
  const dir = join(temp, "library-30");
  const quiet = () => {};
  assert.deepEqual(await ensureLibrary(dir, 30, quiet), { made: true });
  const files = readdirSync(dir, { recursive: true, withFileTypes: true }).filter((e) => /\.(flac|mp3)$/.test(e.name));
  assert.equal(files.length, 30);
  assert.deepEqual(await ensureLibrary(dir, 30, quiet), { made: false });
  // One that was cut short is made again.
  writeFileSync(`${dir}.json`, JSON.stringify({ version: 1, unfinished: true }));
  assert.deepEqual(await ensureLibrary(dir, 30, quiet), { made: true });
  const music = join(temp, "music");
  mkdirSync(music);
  writeFileSync(join(music, "mine.flac"), "x");
  await assert.rejects(ensureLibrary(music, 30, quiet), /not a generated library/);
  assert.ok(existsSync(join(music, "mine.flac")));
});

test("every Local scenario has budgets, and only those are Local", () => {
  for (const id of Object.keys(LOCAL_SCENARIOS)) assert.ok(budgets[id]?.length > 0, id);
  for (const id of ["S1", "S11", "S16-local", "S18", "constructor", ""]) assert.equal(localPlan(id), null, id);
  assert.deepEqual(budgets["S1-local"], budgets.S1);
  assert.deepEqual(budgets["S2-local"], budgets.S2);
  assert.deepEqual(localPlan("S19-1k"), { tracks: 1000, fresh: true, tidal: false, mode: null });
  assert.equal(localPlan("S23-rack").mode, "rack");
});

test("the corpus runs every Local scenario", () => {
  const corpus = readFileSync(new URL("./run-corpus.ps1", import.meta.url), "utf8");
  const list = corpus.match(/\$localScenarios = @\(([^)]*)\)/)[1].match(/[\w-]+/g);
  assert.deepEqual(list.toSorted(), Object.keys(LOCAL_SCENARIOS).toSorted());
  for (const id of list) assert.match(corpus, new RegExp(`"${id}" = @\\(\\d+, \\d+, \\d+\\)`));
});

test("TIDAL is switched in its own section only", () => {
  const on = withTidal(configText(), true);
  assert.match(on, /^disabled = \[\]$/m);
  assert.equal(withTidal(on, false), configText());
  const other = '[content]\ndisabled = ["x"]\n\n[sources]\ndisabled = []\n';
  assert.equal(withTidal(other, false), '[content]\ndisabled = ["x"]\n\n[sources]\ndisabled = ["tidal"]\n');
  assert.throws(() => withTidal("[ui]\n", true), /no \[sources\]/);
});

test("S22 plays three FLAC neighbours of one album", () => {
  const row = (track, album_ref, codec = "flac", available = true) => ({ track, album_ref, available, format: { codec } });
  const rows = [row(1, "a"), row(2, "a", "mp3"), row(3, "a"), row(4, null), row(5, "b"), row(6, "b", "flac", false), row(7, "b"), row(8, "b"), row(9, "b")];
  assert.deepEqual(albumRun(rows).map((r) => r.track), [5, 7, 8]);
  assert.equal(albumRun(rows.slice(0, 4)), null);
});

const scan = (t_ms, event, report = {}) => ({
  kind: "probe", name: "local_scan", t_ms, event,
  ...(event === "finished" ? { seen: 100, added: 0, updated: 0, removed: 0, failed: 0, complete: true, ...report } : {}),
});

test("scans are told apart by what they changed, and the slowest of a kind counts", () => {
  assert.deepEqual(scanMetrics([scan(0, "started"), scan(900, "finished", { added: 100, failed: 2 })]), { scan_ms: 900, scan_files: 98 });
  assert.deepEqual(
    scanMetrics([scan(0, "started"), scan(700, "finished"), scan(2000, "started"), scan(2300, "finished")]),
    { rescan_ms: 700, rescan_files: 100 },
  );
  // Neither a first scan nor a quiet one, cut short, or of nothing at all.
  for (const report of [{ updated: 1 }, { complete: false, added: 100 }, { seen: 0 }]) {
    assert.deepEqual(scanMetrics([scan(0, "started"), scan(5, "finished", report)]), {});
  }
  assert.deepEqual(scanMetrics([scan(5, "finished")]), {});
});

test("a first scan fails on a slow scan, a missing file and a missing row", () => {
  const verdict = (lines) => {
    const runs = [{ id: "r", scenario: "S19-1k", lines }];
    const aggregated = [...aggregate(runs).values()].map((m) => ({ scenario: m.scenario, metrics: m }));
    return evaluate(aggregated, budgets).results.filter((r) => r.status === "fail").map((r) => r.metric);
  };
  const first = { kind: "ui_metrics", t_ms: 400, metrics: { local: { first_tracks_ms: 400 } } };
  const run = (ms, report) => [scan(0, "started"), first, scan(ms, "finished", { seen: 1000, added: 1000, ...report })];
  assert.deepEqual(verdict(run(1800)), []);
  assert.deepEqual(verdict(run(10_001)), ["scan_ms"]);
  assert.deepEqual(verdict(run(1800, { failed: 1 })), ["scan_files"]);
  assert.deepEqual(verdict(run(1800, { complete: false })), ["scan_ms", "scan_files"]);
  assert.deepEqual(verdict([scan(0, "started"), scan(9, "finished", { seen: 1000, added: 1000 })]), ["scan_first_ms"]);
});

test("a transition without any gap is measured, a run without one is not", () => {
  const advance = (gap_ms) => ({ kind: "audio", event: "advance", t_ms: 1, gap_ms });
  assert.equal(metricsFor({ scenario: "S22", lines: [advance(0)] }).advance_max_gap_ms, 0);
  assert.equal(metricsFor({ scenario: "S22", lines: [] }).advance_max_gap_ms, undefined);
});

test("a run is prepared in the harness's folder, and only a data root of its own is reset", () => {
  const base = join(temp, "base");
  const exe = join(temp, "app.exe");
  writeFileSync(exe, "exe");
  // The libraries stand in as made: nothing here reads them.
  mkdirSync(base);
  for (const tracks of [1000, 20_000]) {
    mkdirSync(join(base, `library-${tracks}`));
    writeFileSync(join(base, `library-${tracks}.json`), JSON.stringify({ version: 1, tracks }));
  }
  const run = (command, id) =>
    spawnSync(process.execPath, [fileURLToPath(new URL("./local-run.mjs", import.meta.url)), command, "--scenario", id, "--exe", exe, "--base", base], { encoding: "utf8" });
  const before = (id) => JSON.parse(run("before", id).stdout);
  const config = (root) => readFileSync(join(root, ...(process.platform === "win32" ? ["config"] : []), "config.toml"), "utf8");

  const first = before("S20");
  assert.equal(first.prepare, true);
  assert.equal(first.tracks, 20_000);
  assert.ok(first.dataRoot.startsWith(base));
  run("prepared", "S20");
  assert.equal(before("S21").prepare, false, "one index serves them all");
  assert.match(config(before("S1-local").dataRoot), /^disabled = \[\]$/m);
  assert.match(config(before("S20").dataRoot), /^disabled = \["tidal"\]$/m);
  writeFileSync(exe, "another exe");
  assert.equal(before("S20").prepare, true, "another exe is prepared again");

  const fresh = before("S19-1k");
  assert.equal(fresh.prepare, false);
  assert.notEqual(fresh.dataRoot, first.dataRoot);
  writeFileSync(join(fresh.dataRoot, "local.db"), "old");
  assert.ok(!existsSync(join(before("S19-1k").dataRoot, "local.db")), "S19 starts from nothing");
  rmSync(join(fresh.dataRoot, "oxitide-perf-root.json"));
  const refused = run("before", "S19-1k");
  assert.equal(refused.status, 1);
  assert.match(refused.stderr, /not a perf data root/);
  assert.ok(existsSync(fresh.dataRoot));
});
