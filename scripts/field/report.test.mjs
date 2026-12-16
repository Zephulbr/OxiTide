import assert from "node:assert/strict";
import { test } from "node:test";
import {
  cleanLogRow,
  cutoff,
  defaultLogsDir,
  diskSummary,
  MARKER_BEFORE_MS,
  normalize,
  parseArgs,
  parseRows,
  parseTextLog,
  quantile,
  render,
  summarize,
  withoutDevRuns,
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
    { t: 3, s: "a", kind: "sample" },
    { t: 4, s: "b", kind: "session" },
  ];
  const report = summarize(rows);
  assert.equal(report.sessions[0].ending, "crashed or killed");
  assert.equal(report.sessions[1].ending, "running or crashed");
});

test("a second launch is told apart from a crash", () => {
  const rows = [
    { t: min(0), s: "main", kind: "session" },
    { t: min(1), s: "main", kind: "sample" },
    // Handed over: the running copy wrote second_launch.
    { t: min(10), s: "second", kind: "session" },
    { t: min(10) + 400, s: "second", kind: "mark", name: "services_ready", since_start_ms: 60 },
    { t: min(10) + 500, s: "main", kind: "second_launch" },
    // Older logs: no second_launch row, but the main copy ran around it.
    { t: min(20), s: "older", kind: "session" },
    { t: min(30), s: "main", kind: "sample" },
    { t: min(31), s: "main", kind: "exit" },
    // Alone, ended during startup.
    { t: min(40), s: "alone", kind: "session" },
    { t: min(50), s: "last", kind: "session" },
  ];
  rows.sort((a, b) => a.t - b.t);
  const endings = Object.fromEntries(summarize(rows).sessions.map((s) => [s.s, s.ending]));
  assert.equal(endings.main, "exit");
  assert.equal(endings.second, "second launch, handed to the running copy");
  assert.equal(endings.older, "ended during startup while another copy ran (likely a second launch)");
  assert.equal(endings.alone, "ended during startup (killed, crashed, or an install)");
  assert.equal(endings.last, "running or crashed");
});

test("bridged log rows group by their real target without the build path", () => {
  const row = (file) => ({
    t: 1,
    s: "a",
    kind: "log",
    level: "WARN",
    target: "log",
    message: `skipped 4 bytes of junk at 0 log.target=symphonia_core::formats::probe log.module_path=symphonia_core::formats::probe log.file=${file} log.line=754`,
  });
  assert.deepEqual(cleanLogRow(row("C:\\Users\\runneradmin\\probe.rs")), {
    ...row(""),
    target: "symphonia_core::formats::probe",
    message: "skipped 4 bytes of junk at 0",
  });
  const { problems } = summarize([row("C:\\Users\\runneradmin\\probe.rs"), { ...row("~\\.cargo\\probe.rs"), t: 2 }]);
  assert.equal(problems.length, 1, "one group across builds");
  assert.equal(problems[0].key, "WARN symphonia_core::formats::probe: skipped # bytes of junk at #");
  const own = { t: 1, s: "a", kind: "log", level: "WARN", target: "oxitide_app", message: "plain" };
  assert.equal(cleanLogRow(own), own);
});

test("background work, I/O, handles and disk usage", () => {
  const s = "io";
  const rows = [{ t: min(0), s, kind: "session" }];
  for (let i = 0; i <= 120; i++) {
    rows.push({
      t: min(i),
      s,
      kind: "sample",
      app_cycle_ms: i * 600,
      app_io_read: i * 2 * 1024 * 1024, // 2 MB a minute
      app_io_write: i * 1024 * 1024,
      app_io_other: i * 512 * 1024,
      app_handles: 500 + i, // 60 an hour
      app_threads: 40,
      ctx: { status: "paused", busy: i > 60 ? ["library_scan", "analysis"] : undefined },
    });
  }
  rows.push({ t: min(5), s, kind: "disk", cache_mb: 900, cache_files: 40, data_mb: 1000, data_files: 90 });
  rows.push({ t: min(100), s, kind: "disk", cache_mb: 1200, cache_files: 55, data_mb: 1300, data_files: 105 });
  rows.sort((a, b) => a.t - b.t);
  const { resources } = summarize(rows);
  const states = resources.byState.map((st) => st.state).sort();
  assert.deepEqual(states, ["paused", "paused + library scan, analysis"]);
  const paused = resources.byState.find((st) => st.state === "paused");
  assert.equal(paused.read_mb_per_min.p50, 2);
  assert.equal(paused.write_mb_per_min.p50, 1);
  assert.equal(paused.other_mb_per_min.p50, 0.5);
  const handles = resources.counts.find((c) => c.what === "handles");
  assert.equal(handles.first, 500);
  assert.equal(handles.last, 620);
  assert.ok(Math.abs(handles.per_hour - 60) < 1e-9);
  assert.equal(resources.counts.find((c) => c.what === "threads").per_hour, 0);
  const cache = resources.disk.parts.find((p) => p.name === "cache");
  assert.equal(cache.mb, 1200);
  assert.equal(cache.change_mb, 300);
  const out = render(summarize(rows));
  assert.ok(out.includes("App I/O in MB per minute"));
  assert.ok(out.includes("cache: 1200 MB in 55 files (+300 MB"));
  assert.ok(out.includes("handles 500 → 620"));
});

test("dev runs are left out by their session row, wherever their rows fall", () => {
  const rows = [
    { t: min(0), s: "app", kind: "session", debug: false },
    { t: min(0), s: "dev", kind: "session", debug: true },
    { t: min(0), s: "old", kind: "session" },
    { t: min(5), s: "dev", kind: "js_error", message: "Button is not defined" },
    { t: min(30), s: "app", kind: "sample" },
    { t: min(30), s: "dev", kind: "sample" },
  ];
  const kept = withoutDevRuns(rows);
  assert.deepEqual([...new Set(kept.rows.map((r) => r.s))], ["app", "old"]);
  assert.equal(kept.left_out, 1);
  // Counted only when the dev run has rows in the range.
  assert.equal(withoutDevRuns(rows, min(31)).left_out, 0);
  const report = summarize(rows);
  assert.deepEqual(report.sessions.filter((s) => s.dev).map((s) => s.s), ["dev"]);
  report.devLeftOut = 0;
  assert.ok(render(report).includes("(dev run)"));
  const clean = summarize(kept.rows);
  clean.devLeftOut = kept.left_out;
  const out = render(clean);
  assert.ok(out.includes("1 dev-run session(s) left out"));
  assert.ok(!out.includes("Button is not defined"));
});

test("a visible window's minutes split into in use and left alone", () => {
  const s = "use";
  const rows = [{ t: min(0), s, kind: "session" }];
  for (let i = 0; i <= 4; i++) {
    const ctx = { status: "paused", hidden: i === 4, input_idle_s: i < 2 ? 5 : 600 };
    rows.push({ t: min(i), s, kind: "sample", web_cpu_ms: i * 6000, ctx });
  }
  // Older samples carry no input time and keep the plain state.
  rows.push({ t: min(5), s, kind: "sample", web_cpu_ms: 30_000, ctx: { status: "paused" } });
  const states = summarize(rows).resources.byState.map((st) => `${st.state} ${st.minutes}`).sort();
  assert.deepEqual(states, ["paused 1", "paused, hidden 1", "paused, in use 1", "paused, left alone 2"]);
});

test("disk shows the app's own files once rows carry them, compared like with like", () => {
  const rows = [
    { t: min(0), kind: "disk", cache_mb: 2000, cache_files: 400, data_mb: 2100, data_files: 500 },
    { t: min(10), kind: "disk", cache_mb: 2010, cache_files: 401, data_mb: 2125, data_files: 520, own_mb: 50, own_files: 100 },
    { t: min(20), kind: "disk", cache_mb: 2020, cache_files: 402, data_mb: 2140, data_files: 530, own_mb: 55, own_files: 110 },
  ];
  const disk = diskSummary(rows);
  assert.deepEqual(disk.parts.map((p) => p.name), ["cache", "own", "logs"]);
  const own = disk.parts.find((p) => p.name === "own");
  assert.equal(own.mb, 55);
  assert.equal(own.change_mb, 5);
  assert.equal(own.since, min(10));
  assert.equal(disk.parts.find((p) => p.name === "cache").change_mb, 20);
  // Rows from before 2026-12-16 keep showing data.
  assert.deepEqual(diskSummary(rows.slice(0, 1)).parts.map((p) => p.name), ["cache", "data", "logs"]);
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
  assert.deepEqual(parseArgs(["--days", "3", "--json"]), { dir: null, days: 3, since: null, json: true, dev: false });
  assert.equal(parseArgs(["--dev"]).dev, true);
  assert.throws(() => parseArgs(["--days", "0"]));
  assert.throws(() => parseArgs(["--nope"]));
  assert.equal(cutoff({ days: 1, since: null }, T0), T0 - 86_400_000);
  assert.equal(cutoff({ days: 7, since: "2026-11-30" }), Date.parse("2026-11-30T00:00:00"));
  assert.ok(defaultLogsDir("win32", { APPDATA: "C:\\Users\\x\\AppData\\Roaming" }).includes("OxiTide Preview"));
  assert.ok(defaultLogsDir("linux", { XDG_CONFIG_HOME: "/home/x/.config" }).includes("oxitidepreview"));
});
