import assert from "node:assert/strict";
import { test } from "node:test";
import {
  cutoff,
  defaultLogsDir,
  MARKER_BEFORE_MS,
  normalize,
  parseArgs,
  parseRows,
  parseTextLog,
  quantile,
  render,
  summarize,
} from "./report.mjs";

const T0 = Date.parse("2026-11-30T12:00:00Z");
const min = (n) => T0 + n * 60_000;

/// One session of two hours: start-up, plays, samples, a warning, a marker.
function fixture() {
  const s = "100-1796083";
  const rows = [
    { t: min(0), s, kind: "session", version: "2.0.0-0" },
    { t: min(0), s, kind: "mark", name: "config_loaded", since_start_ms: 120 },
    { t: min(0), s, kind: "mark", name: "ui_ready", since_start_ms: 900 },
    { t: min(1), s, kind: "audio", event: "resolve_start", track: "tidal:1" },
    { t: min(1) + 300, s, kind: "audio", event: "cache_miss", track: "tidal:1" },
    { t: min(1) + 800, s, kind: "audio", event: "first_pcm", track: "tidal:1" },
    { t: min(1) + 800, s, kind: "ttfs", ms: 850, track: "tidal:1" },
    { t: min(5), s, kind: "audio", event: "advance", track: "tidal:2", gap_ms: 4 },
    { t: min(9), s, kind: "audio", event: "advance", track: "tidal:3", gap_ms: 240 },
    { t: min(9), s, kind: "audio", event: "underrun", track: "tidal:3", count: 2 },
    { t: min(9), s, kind: "audio", event: "cache_hit", track: "tidal:3" },
    { t: min(10), s, kind: "route", route: "album" },
    { t: min(10), s, kind: "long_frame", ms: 310, route: "album", script: "render @ index.js" },
    { t: min(11), s, kind: "invoke_error", command: "get_album", ms: 40, message: "api error 404 for 12345" },
    { t: min(12), s, kind: "invoke_error", command: "get_album", ms: 41, message: "api error 404 for 67890" },
    { t: min(12), s, kind: "log", level: "WARN", target: "oxitide_tidal::client", message: "GET retry 2 of 3" },
    { t: min(13), s, kind: "log", level: "WARN", target: "oxitide_tidal::client", message: "GET retry 3 of 3" },
    { t: min(14), s, kind: "marker", id: 1, source: "tray", ctx: { status: "playing", track: "tidal:3", position_ms: 61000, output: "shared" }, mem_mb: 310 },
    { t: min(14) + 5_000, s, kind: "marker_note", id: 1, note: "the album page froze" },
    { t: min(200), s, kind: "route", route: "far away" },
  ];
  // Samples every minute: playing visible for 60 min, then hidden for 60.
  for (let i = 0; i <= 120; i++) {
    rows.push({
      t: min(i),
      s,
      kind: "sample",
      mem_mb: 300 + i,
      private_mb: 200,
      app_cycle_ms: i * 600, // 1 % of a core
      web_cycle_ms: i * (i <= 60 ? 6_000 : 0), // 10 % while visible
      ipc_events: i * 120,
      ctx: { status: "playing", hidden: i > 60 },
    });
  }
  rows.push({ t: min(121), s, kind: "exit" });
  rows.sort((a, b) => a.t - b.t);
  const text = [
    { t: min(13) + 30_000, level: "WARN", text: "oxitide_tidal::client: GET retry 3 of 3" },
    { t: min(30), level: "INFO", text: "outside the window" },
  ];
  return { rows, text };
}

test("JSONL lines parse, broken ones are counted", () => {
  const { rows, bad } = parseRows('{"t":1,"kind":"a"}\n{"t":2,"kind"\n\n{"kind":"no time"}\n');
  assert.equal(rows.length, 1);
  assert.equal(bad, 2);
});

test("text log lines carry their UTC time, level, and continuations", () => {
  const lines = parseTextLog(
    "2026-11-30T12:00:01.123456Z  WARN oxitide_app: first\n  more detail\n2026-11-30T12:00:02Z ERROR x: second\n",
  );
  assert.equal(lines.length, 2);
  assert.equal(lines[0].t, Date.parse("2026-11-30T12:00:01.123Z"));
  assert.equal(lines[0].level, "WARN");
  assert.equal(lines[0].text, "oxitide_app: first | more detail");
  assert.equal(lines[1].level, "ERROR");
});

test("quantiles and normalizing", () => {
  assert.equal(quantile([5, 1, 3, 2, 4], 0.5), 3);
  assert.equal(quantile([1, 2, 3, 4, 5, 6, 7, 8, 9, 10], 0.95), 10);
  assert.equal(quantile([], 0.5), null);
  assert.equal(normalize("api error 404 for 12345"), "api error # for #");
  assert.equal(normalize("track deadbeefcafe failed"), "track # failed");
});

test("sessions, startup and playback", () => {
  const { rows, text } = fixture();
  const report = summarize(rows, text);
  assert.equal(report.sessions.length, 1);
  assert.equal(report.sessions[0].ending, "exit");
  assert.deepEqual(report.startup.map((m) => m.name), ["config_loaded", "ui_ready"]);
  assert.equal(report.playback.ttfs.max, 850);
  assert.deepEqual(report.playback.slowStarts[0].stages, { resolve_start: 800, cache_miss: 500 });
  assert.equal(report.playback.gaps.n, 2);
  assert.equal(report.playback.audibleGaps.length, 1);
  assert.equal(report.playback.underruns, 2);
  assert.equal(report.playback.cache.hitRate, 0.5);
});

test("a session without an exit row is a crash unless it is the newest", () => {
  const rows = [
    { t: 1, s: "a", kind: "session" },
    { t: 2, s: "a", kind: "mark", name: "x", since_start_ms: 1 },
    { t: 3, s: "b", kind: "session" },
  ];
  const report = summarize(rows);
  assert.equal(report.sessions[0].ending, "crashed or killed");
  assert.equal(report.sessions[1].ending, "running or crashed");
});

test("CPU, IPC and memory by state come from consecutive samples", () => {
  const { rows } = fixture();
  const { resources } = summarize(rows);
  const visible = resources.byState.find((s) => s.state === "playing");
  const hidden = resources.byState.find((s) => s.state === "playing, hidden");
  assert.equal(visible.minutes, 60);
  assert.equal(hidden.minutes, 60);
  assert.ok(Math.abs(visible.app_pct.p50 - 1) < 1e-9);
  assert.ok(Math.abs(visible.web_pct.p50 - 10) < 1e-9);
  assert.equal(hidden.web_pct.p50, 0);
  assert.equal(visible.ipc_per_min.p50, 120);
  const memory = resources.memory[0];
  assert.equal(memory.peak_mb, 420);
  assert.ok(Math.abs(memory.mb_per_hour - 60) < 1e-9);
});

test("UI rows group by page, command and normalized message", () => {
  const { rows } = fixture();
  const { ui, problems } = summarize(rows);
  assert.equal(ui.longFrames[0].route, "album");
  assert.equal(ui.longFrames[0].topScript, "render @ index.js");
  assert.equal(ui.failedCommands.length, 1, "the two 404s are one group");
  assert.equal(ui.failedCommands[0].count, 2);
  assert.equal(problems[0].count, 2);
});

test("a marker carries its note and the rows and text lines around it", () => {
  const { rows, text } = fixture();
  const [marker] = summarize(rows, text).markers;
  assert.equal(marker.note, "the album page froze");
  assert.equal(marker.ctx.track, "tidal:3");
  assert.ok(marker.rows.every((r) => r.t >= marker.t - MARKER_BEFORE_MS));
  assert.ok(marker.rows.some((r) => r.kind === "invoke_error"));
  assert.ok(!marker.rows.some((r) => r.kind === "marker_note"));
  assert.ok(!marker.rows.some((r) => r.route === "far away"));
  assert.deepEqual(marker.text.map((l) => l.level), ["WARN"]);
});

test("the rendered report names every section and the marker", () => {
  const { rows, text } = fixture();
  const out = render(summarize(rows, text));
  for (const heading of ["## Sessions", "## Startup", "## Playback", "## Resources", "## UI", "## Warnings and errors", "## Marked problems (1)"]) {
    assert.ok(out.includes(heading), heading);
  }
  assert.ok(out.includes("Note: the album page froze"));
  assert.equal(render(summarize([])), "No field rows in this range.");
});

test("arguments, the range and the default folder", () => {
  assert.deepEqual(parseArgs(["--days", "3", "--json"]), { dir: null, days: 3, since: null, json: true });
  assert.throws(() => parseArgs(["--days", "0"]));
  assert.throws(() => parseArgs(["--nope"]));
  assert.equal(cutoff({ days: 1, since: null }, T0), T0 - 86_400_000);
  assert.equal(cutoff({ days: 7, since: "2026-11-30" }), Date.parse("2026-11-30T00:00:00"));
  assert.ok(defaultLogsDir("win32", { APPDATA: "C:\\Users\\x\\AppData\\Roaming" }).includes("OxiTide Preview"));
  assert.ok(defaultLogsDir("linux", { XDG_CONFIG_HOME: "/home/x/.config" }).includes("oxitidepreview"));
});
