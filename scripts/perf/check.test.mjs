import { test } from "node:test";
import assert from "node:assert/strict";
import {
  aggregate,
  bufferingMetrics,
  cpuPercent,
  driveMetrics,
  evaluate,
  idleEvents,
  metricsFor,
  metricsTable,
  pageMetrics,
  perMinute,
  readRuns,
  s18Metrics,
  threadMetrics,
  unmatchedScenarios,
} from "./check.mjs";
import { commandChannel } from "./cdp.mjs";
import { S18_EDITS, S18_ITEMS, s18Item, s18Plan, s18StatusProblem, s18SyncMs } from "./s18.mjs";
import { cacheSettled, soakDone, soakPlan } from "./soak.mjs";
import {
  analysisOutcome,
  localQueueItem,
  longRows,
  requireLongTracks,
  S16_MIN_TRACK_SECS,
  S16_SCENARIOS,
  s16Plan,
} from "./s16.mjs";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

function runFile(lines) {
  const dir = mkdtempSync(join(tmpdir(), "oxitide-perf-check-"));
  const file = join(dir, "S1-1.jsonl");
  writeFileSync(file, lines.map((l) => JSON.stringify(l)).join("\n") + "\n");
  return file;
}

test("readRuns groups lines by run id", () => {
  const file = runFile([
    { kind: "session", run_id: "S1-1", scenario: "S1" },
    { kind: "mark", name: "first_paint", t_ms: 900, unix_ms: 1 },
    { kind: "mark", name: "ui_ready", t_ms: 2000, unix_ms: 2 },
  ]);
  const runs = readRuns([file]);
  assert.equal(runs.length, 1);
  assert.equal(runs[0].id, "S1-1");
  assert.equal(runs[0].lines.length, 3);
});

test("metricsFor derives mark, ttfs, frame, and memory metrics", () => {
  const file = runFile([
    { kind: "session", run_id: "S3-hit-1", scenario: "S3-hit" },
    { kind: "mark", name: "first_paint", t_ms: 800, unix_ms: 1 },
    { kind: "ttfs", ms: 250, t_ms: 900 },
    { kind: "audio", event: "cache_hit", track_id: 1, t_ms: 890 },
    { kind: "audio", event: "advance", track_id: 2, gap_ms: 40, t_ms: 2000 },
    { kind: "memory", mb: 300, t_ms: 100 },
    { kind: "memory", mb: 340, t_ms: 5000 },
    { kind: "ui_metrics", t_ms: 5100, metrics: { frames: { count: 700, p50: 4, p95: 10, p99: 12, max: 20 }, long_tasks: { count: 0, max_ms: 0 }, mode: "instrument" } },
  ]);
  const [run] = readRuns([file]);
  const metrics = metricsFor(run);
  assert.equal(metrics.first_paint_ms, 800);
  assert.equal(metrics.ttfs_ms, 250);
  assert.equal(metrics.cache_hits, 1);
  assert.equal(metrics.advance_max_gap_ms, 40);
  assert.equal(metrics.memory_max_mb, 340);
  assert.equal(metrics.memory_drift_mb, 40);
  assert.equal(metrics["frame_p95_ms:instrument"], 10);
  assert.equal(metrics["frame_p99_ms:instrument"], 12);
});

test("underrun_count sums underrun rows, reads 0 for a clean playing run, and is absent without playback", () => {
  const playing = (rows) => metricsFor(readRuns([runFile([
    { kind: "session", run_id: "S4-1", scenario: "S4" },
    ...rows,
  ])])[0]);
  const noisy = playing([
    { kind: "audio", event: "first_pcm", track_id: 1, t_ms: 100 },
    { kind: "audio", event: "underrun", track_id: 1, count: 2, t_ms: 500 },
    { kind: "audio", event: "underrun", track_id: 2, count: 1, t_ms: 900 },
  ]);
  assert.equal(noisy.underrun_count, 3);
  const clean = playing([{ kind: "audio", event: "first_pcm", track_id: 1, t_ms: 100 }]);
  assert.equal(clean.underrun_count, 0);
  const idle = playing([{ kind: "mark", name: "first_paint", t_ms: 800, unix_ms: 1 }]);
  assert.equal(idle.underrun_count, undefined);
  const windowed = playing([
    { kind: "audio", event: "first_pcm", track_id: 1, t_ms: 100 },
    { kind: "audio", event: "underrun", track_id: 1, count: 4, t_ms: 200 },
    { kind: "mark", name: "measure_start", t_ms: 1000, unix_ms: 2 },
    { kind: "audio", event: "underrun", track_id: 1, count: 1, t_ms: 1500 },
  ]);
  assert.equal(windowed.underrun_count, 1, "only the measured window counts");
});

test("ttfs attribution derives resolve, fetch, and open stages", () => {
  const file = runFile([
    { kind: "session", run_id: "S3-miss-1", scenario: "S3-miss" },
    { kind: "audio", event: "resolve_start", track_id: 1, t_ms: 100 },
    { kind: "audio", event: "decode_start", track_id: 1, t_ms: 300 },
    { kind: "audio", event: "info_ready", track_id: 1, t_ms: 900 },
    { kind: "audio", event: "output_opened", track_id: 1, t_ms: 1000 },
    { kind: "audio", event: "first_pcm", track_id: 1, t_ms: 1040 },
  ]);
  const metrics = metricsFor(readRuns([file])[0]);
  assert.equal(metrics.resolve_ms, 200);
  assert.equal(metrics.fetch_ms, 600);
  assert.equal(metrics.output_open_ms, 100);
});

test("evaluate flags a budget breach and passes within budget", () => {
  const config = {
    S1: [{ metric: "first_paint_ms", max: 1500 }],
  };
  const pass = evaluate([{ scenario: "S1", metrics: { first_paint_ms: 900 } }], config);
  assert.equal(pass.ok, true);
  const fail = evaluate([{ scenario: "S1", metrics: { first_paint_ms: 1600 } }], config);
  assert.equal(fail.ok, false);
  const unmeasured = evaluate([{ scenario: "S1", metrics: {} }], config);
  assert.equal(unmeasured.ok, true);
  assert.equal(unmeasured.results[0].status, "unmeasured");
});

test("evaluate supports a minimum floor", () => {
  const config = { S8: [{ metric: "cache_hit_rate", min: 0.9 }] };
  const pass = evaluate([{ scenario: "S8", metrics: { cache_hit_rate: 0.95 } }], config);
  assert.equal(pass.ok, true);
  const fail = evaluate([{ scenario: "S8", metrics: { cache_hit_rate: 0.5 } }], config);
  assert.equal(fail.ok, false);
});

test("unmatchedScenarios treats explicit empty budgets as informational, not missing", () => {
  const config = { S7: [], S1: [{ metric: "first_paint_ms", max: 1500 }] };
  const runs = [{ scenario: "S7" }, { scenario: "S1" }, { scenario: "S9" }];
  const { missing, informational } = unmatchedScenarios(runs, config);
  assert.deepEqual(informational, ["S7"]);
  assert.deepEqual(missing, ["S9"]);
});

test("explicit empty budgets yield ok with no results (informational exit path)", () => {
  const { ok, results } = evaluate([{ scenario: "S7", metrics: {} }], { S7: [] });
  assert.equal(ok, true);
  assert.equal(results.length, 0);
});

test("a run with no cache hits fails a cache_hits floor instead of going unmeasured", () => {
  const file = runFile([
    { kind: "session", run_id: "S3-hit-2", scenario: "S3-hit" },
    { kind: "ttfs", ms: 260, t_ms: 900 },
    { kind: "audio", event: "cache_miss", track_id: 1, t_ms: 890 },
  ]);
  const [run] = readRuns([file]);
  const metrics = metricsFor(run);
  assert.equal(metrics.cache_hits, 0);
  assert.equal(metrics.cache_misses, 1);
  const { ok, results } = evaluate([{ scenario: "S3-hit", metrics }], {
    "S3-hit": [{ metric: "cache_hits", min: 1 }],
  });
  assert.equal(results[0].status, "fail");
  assert.equal(ok, false);
});

test("cache_hit_rate_last10 measures only the tail decisions", () => {
  const events = [];
  for (let i = 0; i < 5; i++) events.push({ kind: "audio", event: "cache_miss", track_id: i, t_ms: i });
  for (let i = 0; i < 10; i++) events.push({ kind: "audio", event: "cache_hit", track_id: i, t_ms: 10 + i });
  const file = runFile([{ kind: "session", run_id: "S8-1", scenario: "S8" }, ...events]);
  const [run] = readRuns([file]);
  const metrics = metricsFor(run);
  assert.equal(metrics.cache_hits, 10);
  assert.equal(metrics.cache_misses, 5);
  assert.equal(metrics.cache_hit_rate, 10 / 15);
  assert.equal(metrics.cache_hit_rate_last10, 1);
});

function hitFile(runId, hits, misses) {
  const lines = [{ kind: "session", run_id: runId, scenario: "S8" }];
  for (let i = 0; i < hits; i++) lines.push({ kind: "audio", event: "cache_hit", track_id: i, t_ms: i });
  for (let i = 0; i < misses; i++) lines.push({ kind: "audio", event: "cache_miss", track_id: i, t_ms: 100 + i });
  return runFile(lines);
}

test("min budgets use the minimum across runs while max budgets keep the p95", () => {
  const files = [0, 2, 2, 2, 2].map((hits, i) => hitFile(`S8-${i}`, hits, 0));
  const aggregated = [...aggregate(readRuns(files)).values()].map((m) => ({ scenario: m.scenario, metrics: m }));
  const fail = evaluate(aggregated, { S8: [{ metric: "cache_hits", min: 1 }] });
  assert.equal(fail.results[0].value, 0);
  assert.equal(fail.results[0].status, "fail");
  assert.equal(fail.ok, false);
  const maxFail = evaluate(aggregated, { S8: [{ metric: "cache_hits", max: 1 }] });
  assert.equal(maxFail.results[0].value, 2);
  assert.equal(maxFail.results[0].status, "fail");
  const maxPass = evaluate(aggregated, { S8: [{ metric: "cache_hits", max: 2 }] });
  assert.equal(maxPass.results[0].status, "pass");
});

test("median budgets check the median run, so one noisy run does not fail them", () => {
  const files = [1, 1, 2, 2, 9].map((hits, i) => hitFile(`S8-${i}`, hits, 0));
  const aggregated = [...aggregate(readRuns(files)).values()].map((m) => ({ scenario: m.scenario, metrics: m }));
  const median = evaluate(aggregated, { S8: [{ metric: "cache_hits", max: 2, of: "median" }] });
  assert.equal(median.results[0].value, 2);
  assert.equal(median.results[0].status, "pass");
  assert.equal(median.results[0].bound, "median max");
  const worst = evaluate(aggregated, { S8: [{ metric: "cache_hits", max: 2 }] });
  assert.equal(worst.results[0].value, 9);
  assert.equal(worst.results[0].status, "fail");
  const regressed = evaluate(aggregated, { S8: [{ metric: "cache_hits", max: 1, of: "median" }] });
  assert.equal(regressed.results[0].status, "fail");
});

test("ui interaction metrics aggregate S6 filter and sort maxima", () => {
  const file = runFile([
    { kind: "session", run_id: "S6-1", scenario: "S6" },
    {
      kind: "ui_metrics",
      t_ms: 1,
      metrics: {
        interactions: { filter_count: 2, filter_max_ms: 18, sort_count: 1, sort_max_ms: 40 },
      },
    },
    {
      kind: "ui_metrics",
      t_ms: 2,
      metrics: {
        interactions: { filter_count: 1, filter_max_ms: 27, sort_count: 1, sort_max_ms: 33 },
      },
    },
  ]);
  const metrics = metricsFor(readRuns([file])[0]);
  assert.equal(metrics.filter_max_ms, 27);
  assert.equal(metrics.sort_max_ms, 40);
});

test("startup step metric measures the largest app-owned pre-paint step", () => {
  const file = runFile([
    { kind: "session", run_id: "S1-2", scenario: "S1" },
    { kind: "mark", name: "logging_ready", t_ms: 390 },
    { kind: "mark", name: "config_loaded", t_ms: 391 },
    { kind: "mark", name: "cache_ready", t_ms: 392 },
    { kind: "mark", name: "services_ready", t_ms: 441 },
    { kind: "mark", name: "window_shown", t_ms: 805 },
  ]);
  const metrics = metricsFor(readRuns([file])[0]);
  assert.equal(metrics.startup_step_max_ms, 49);
});

test("zero-count interaction submissions do not fabricate zero metrics", () => {
  const file = runFile([
    { kind: "session", run_id: "S6-2", scenario: "S6" },
    {
      kind: "ui_metrics",
      t_ms: 1,
      metrics: {
        interactions: { filter_count: 0, filter_max_ms: 0, sort_count: 0, sort_max_ms: 0 },
      },
    },
  ]);
  const metrics = metricsFor(readRuns([file])[0]);
  assert.equal(metrics.filter_max_ms, undefined);
  assert.equal(metrics.sort_max_ms, undefined);
});

test("a required budget fails when the metric is missing", () => {
  const { ok, results } = evaluate(
    [{ scenario: "S6", metrics: {} }],
    { S6: [{ metric: "filter_max_ms", max: 50, required: true }] },
  );
  assert.equal(results[0].status, "fail");
  assert.equal(ok, false);
  const optional = evaluate(
    [{ scenario: "S6", metrics: {} }],
    { S6: [{ metric: "filter_max_ms", max: 50 }] },
  );
  assert.equal(optional.results[0].status, "unmeasured");
  assert.equal(optional.ok, true);
});

test("page and album interactions aggregate into their metrics", () => {
  const file = runFile([
    { kind: "session", run_id: "S5-instrument-1", scenario: "S5-instrument" },
    {
      kind: "ui_metrics",
      t_ms: 1,
      metrics: {
        mode: "instrument",
        interactions: {
          page_count: 1,
          page_max_ms: 210,
          album_count: 1,
          album_max_ms: 640,
          filter_count: 0,
          filter_max_ms: 0,
          sort_count: 0,
          sort_max_ms: 0,
          queue_count: 0,
          queue_max_ms: 0,
        },
      },
    },
  ]);
  const metrics = metricsFor(readRuns([file])[0]);
  assert.equal(metrics.page_open_ms, 210);
  assert.equal(metrics.album_open_ms, 640);
});

test("queue build samples aggregate into queue_build_ms", () => {
  const file = runFile([
    { kind: "session", run_id: "S7-1", scenario: "S7" },
    {
      kind: "ui_metrics",
      t_ms: 1,
      metrics: {
        interactions: {
          queue_count: 1,
          queue_max_ms: 123,
          filter_count: 0,
          filter_max_ms: 0,
          sort_count: 0,
          sort_max_ms: 0,
        },
      },
    },
  ]);
  const metrics = metricsFor(readRuns([file])[0]);
  assert.equal(metrics.queue_build_ms, 123);
});

test("soak drift measures from a settled baseline, not the cold first sample", () => {
  const file = runFile([
    { kind: "session", run_id: "S9-1", scenario: "S9" },
    { kind: "memory", mb: 363, t_ms: 2500 },
    { kind: "memory", mb: 551, t_ms: 120000 },
    { kind: "memory", mb: 552, t_ms: 240000 },
    { kind: "memory", mb: 560, t_ms: 6000000 },
    { kind: "memory", mb: 565, t_ms: 7180000 },
    { kind: "memory", mb: 566, t_ms: 7190000 },
  ]);
  const metrics = metricsFor(readRuns([file])[0]);
  assert.equal(metrics.memory_max_mb, 566);
  assert.equal(metrics.memory_drift_mb, 14);
  assert.ok(metrics.memory_drift_mb < 50);
});

test("app-only soak drift uses the self process rows", () => {
  const file = runFile([
    { kind: "session", run_id: "S9-2", scenario: "S9" },
    { kind: "memory", mb: 363, t_ms: 2500 },
    { kind: "memory_process", name: "oxitide-app.exe", self: true, mb: 47, t_ms: 2500 },
    { kind: "memory_process", name: "msedgewebview2.exe", self: false, mb: 306, t_ms: 2500 },
    { kind: "memory", mb: 551, t_ms: 120000 },
    { kind: "memory_process", name: "oxitide-app.exe", self: true, mb: 85, t_ms: 120000 },
    { kind: "memory_process", name: "msedgewebview2.exe", self: false, mb: 456, t_ms: 120000 },
    { kind: "memory", mb: 566, t_ms: 7190000 },
    { kind: "memory_process", name: "oxitide-app.exe", self: true, mb: 86, t_ms: 7190000 },
    { kind: "memory_process", name: "msedgewebview2.exe", self: false, mb: 470, t_ms: 7190000 },
  ]);
  const metrics = metricsFor(readRuns([file])[0]);
  assert.equal(metrics.memory_drift_app_mb, 1);
});

test("partial frame windows do not set the frame percentiles", () => {
  const file = runFile([
    { kind: "session", run_id: "S5-instrument-1", scenario: "S5-instrument" },
    {
      kind: "ui_metrics",
      t_ms: 1,
      metrics: {
        mode: "instrument",
        frames: { count: 95, p50: 7, p95: 7.1, p99: 41.7, max: 41.7 },
        long_tasks: { count: 0, max_ms: 0 },
      },
    },
    {
      kind: "ui_metrics",
      t_ms: 2,
      metrics: {
        mode: "instrument",
        frames: { count: 700, p50: 7, p95: 7.1, p99: 13.9, max: 34.8 },
        long_tasks: { count: 0, max_ms: 0 },
      },
    },
  ]);
  const metrics = metricsFor(readRuns([file])[0]);
  assert.equal(metrics["frame_p95_ms:instrument"], 7.1);
  assert.equal(metrics["frame_p99_ms:instrument"], 13.9);
});

test("a run with only partial frame windows leaves the frame rows unmeasured", () => {
  const file = runFile([
    { kind: "session", run_id: "S5-instrument-2", scenario: "S5-instrument" },
    {
      kind: "ui_metrics",
      t_ms: 1,
      metrics: {
        mode: "instrument",
        frames: { count: 95, p50: 7, p95: 7.1, p99: 41.7, max: 41.7 },
        long_tasks: { count: 0, max_ms: 0 },
      },
    },
  ]);
  const metrics = metricsFor(readRuns([file])[0]);
  assert.equal(metrics["frame_p95_ms:instrument"], undefined);
  assert.equal(metrics["frame_p99_ms:instrument"], undefined);
});

test("frame and long-task rows before measure_start are not counted", () => {
  const ui = (t_ms, p95, p99, longMax) => ({
    kind: "ui_metrics",
    t_ms,
    metrics: {
      mode: "rack",
      frames: { count: 600, p50: 6.9, p95, p99, max: p99 },
      long_tasks: { count: 1, max_ms: longMax },
    },
  });
  const file = runFile([
    { kind: "session", run_id: "S13-9", scenario: "S13" },
    // Start-up and the switch to Rack, before the steady window.
    ui(3800, 20.8, 34.6, 105),
    { kind: "mark", name: "measure_start", t_ms: 6600, unix_ms: 1 },
    ui(10_000, 7.1, 7.2, 0),
    ui(15_000, 7.1, 7.3, 0),
  ]);
  const metrics = metricsFor(readRuns([file])[0]);
  assert.equal(metrics["frame_p95_ms:rack"], 7.1);
  assert.equal(metrics["frame_p99_ms:rack"], 7.3);
  assert.equal(metrics.long_task_max_ms, 0);
});

test("app-only drift is required and unmeasured without per-process rows", () => {
  const file = runFile([
    { kind: "session", run_id: "S9-3", scenario: "S9" },
    { kind: "memory", mb: 500, t_ms: 120000 },
    { kind: "memory", mb: 520, t_ms: 7190000 },
  ]);
  const metrics = metricsFor(readRuns([file])[0]);
  assert.equal(metrics.memory_drift_app_mb, undefined);
  const { ok, results } = evaluate([{ scenario: "S9", metrics }], {
    S9: [{ metric: "memory_drift_app_mb", max: 25, required: true }],
  });
  assert.equal(results[0].status, "fail");
  assert.equal(ok, false);
});

test("cpuPercent sums per-process deltas by group over the window", () => {
  const rows = [
    { pid: 1, self: true, cpu_ms: 100, t_ms: 0 },
    { pid: 2, self: false, cpu_ms: 1000, t_ms: 0 },
    { pid: 1, self: true, cpu_ms: 300, t_ms: 10_000 },
    { pid: 2, self: false, cpu_ms: 1500, t_ms: 10_000 },
    // Seen once (started mid-run): contributes nothing.
    { pid: 3, self: false, cpu_ms: 9000, t_ms: 10_000 },
  ];
  const cpu = cpuPercent(rows);
  assert.equal(cpu.app, 2); // 200 ms over 10 s
  assert.equal(cpu.webview, 5); // 500 ms over 10 s
  assert.equal(cpuPercent([]), null);
  assert.equal(cpuPercent([{ pid: 1, self: true, cpu_ms: 1, t_ms: 5 }]), null);
});

test("cpuPercent prefers the cycle-based cpu time when every row has it", () => {
  const rows = [
    { pid: 1, self: true, cpu_ms: 100, cpu_cycle_ms: 100, t_ms: 0 },
    { pid: 2, self: false, cpu_ms: 1000, cpu_cycle_ms: 1000, t_ms: 0 },
    // Tick-sampled time overstates this window; the cycle count does not.
    { pid: 1, self: true, cpu_ms: 300, cpu_cycle_ms: 200, t_ms: 10_000 },
    { pid: 2, self: false, cpu_ms: 3000, cpu_cycle_ms: 2000, t_ms: 10_000 },
  ];
  const cpu = cpuPercent(rows);
  assert.equal(cpu.app, 1); // 100 ms over 10 s
  assert.equal(cpu.webview, 10); // 1000 ms over 10 s
  // An older run without the field keeps the tick-based time.
  const legacy = cpuPercent(rows.map(({ cpu_cycle_ms, ...r }) => r));
  assert.equal(legacy.app, 2);
  assert.equal(legacy.webview, 20);
});

test("perMinute rates a cumulative counter", () => {
  const rows = [
    { events: 10, t_ms: 0 },
    { events: 40, t_ms: 30_000 },
  ];
  assert.equal(perMinute(rows, "events"), 60);
  assert.equal(perMinute(rows.slice(0, 1), "events"), null);
});

test("metricsFor derives cpu, private and ipc rates from the measure_start mark", () => {
  const file = runFile([
    { kind: "session", run_id: "S11-1", scenario: "S11" },
    { kind: "memory", mb: 500, private_mb: 300, t_ms: 0 },
    { kind: "memory_process", pid: 1, self: true, cpu_ms: 5000, mb: 50, t_ms: 0 },
    { kind: "ipc", events: 100, bytes: 1_000_000, t_ms: 0 },
    { kind: "mark", name: "measure_start", t_ms: 1000, unix_ms: 1 },
    { kind: "memory", mb: 510, private_mb: 320, t_ms: 2000 },
    { kind: "memory_process", pid: 1, self: true, cpu_ms: 5100, mb: 50, t_ms: 2000 },
    { kind: "ipc", events: 100, bytes: 1_000_000, t_ms: 2000 },
    { kind: "memory_process", pid: 1, self: true, cpu_ms: 5300, mb: 50, t_ms: 62_000 },
    { kind: "ipc", events: 220, bytes: 1_102_400, t_ms: 62_000 },
  ]);
  const metrics = metricsFor(readRuns([file])[0]);
  assert.equal(metrics.private_max_mb, 320);
  // Start-up CPU before the mark is excluded: 200 ms over 60 s.
  assert.ok(Math.abs(metrics.cpu_app_pct - 200 / 60_000 * 100) < 1e-9);
  assert.equal(metrics.ipc_events_per_min, 120);
  assert.equal(metrics.ipc_kb_per_min, 100);
  // Nothing played, so every event in the window is idle.
  assert.equal(metrics.ipc_idle_events, 120);
});

test("idleEvents counts only growth outside the window after each track start", () => {
  // S12's shape: a burst in the samples just after a track starts, then flat.
  const samples = [
    { events: 8, t_ms: 24_000 },
    { events: 8, t_ms: 198_000 },
    { events: 13, t_ms: 200_000 }, // first_pcm at 199_500
    { events: 15, t_ms: 204_000 }, // still within 10 s of it
    { events: 15, t_ms: 300_000 },
    { events: 16, t_ms: 302_000 }, // a stray event, no track change near
  ];
  assert.equal(idleEvents(samples, [3_000, 199_500]), 1);
  // A track start just before an interval still covers it.
  assert.equal(idleEvents(samples, [3_000, 199_500, 295_000]), 0);
  // A start just after the interval does too (a reopening transition sends
  // its events before the first PCM write), but not one beyond the lead.
  assert.equal(idleEvents(samples, [3_000, 199_500, 302_010]), 0);
  assert.equal(idleEvents(samples, [3_000, 199_500, 305_000]), 1);
  assert.equal(idleEvents(samples.slice(0, 1), []), null);
});

test("idleEvents opens a track change at its info_ready", () => {
  // 2026-11-11 S12: a 4 s crossfade across a format change fades the old
  // tail out, then reopens; now_playing lands ~4 s before first_pcm.
  const samples = [
    { events: 8, t_ms: 24_000 },
    { events: 8, t_ms: 202_428 },
    { events: 11, t_ms: 204_433 }, // info_ready at 204_853
    { events: 12, t_ms: 206_438 },
    { events: 13, t_ms: 208_443 }, // first_pcm at 208_646
    { events: 13, t_ms: 300_000 },
  ];
  assert.equal(idleEvents(samples, [3_000, 208_646]), 4);
  assert.equal(idleEvents(samples, [3_000, { at: 208_646, from: 204_853 }]), 0);
  // An info_ready after first_pcm never moves the start later.
  assert.equal(idleEvents(samples, [3_000, { at: 208_646, from: 209_000 }]), 4);
});

test("metricsFor starts a track change at info_ready, within the cap", () => {
  const lines = (infoAt) => [
    { kind: "mark", name: "measure_start", t_ms: 20_000 },
    { kind: "audio", event: "info_ready", t_ms: 3_000 },
    { kind: "audio", event: "first_pcm", t_ms: 3_100 },
    { kind: "ipc", events: 8, bytes: 0, t_ms: 24_000 },
    { kind: "ipc", events: 8, bytes: 0, t_ms: 202_428 },
    { kind: "audio", event: "info_ready", t_ms: infoAt },
    { kind: "ipc", events: 11, bytes: 0, t_ms: 204_433 },
    { kind: "ipc", events: 13, bytes: 0, t_ms: 208_443 },
    { kind: "audio", event: "first_pcm", t_ms: 208_646 },
    { kind: "ipc", events: 13, bytes: 0, t_ms: 300_000 },
  ];
  assert.equal(metricsFor({ scenario: "S12", lines: lines(204_853) }).ipc_idle_events, 0);
  // An announcement more than 15 s back is not this change.
  assert.equal(metricsFor({ scenario: "S12", lines: lines(150_000) }).ipc_idle_events, 3);
});

test("metricsFor reads S12 track-change bursts as not idle", () => {
  const file = runFile([
    { kind: "session", run_id: "S12-1", scenario: "S12" },
    { kind: "audio", event: "first_pcm", track_id: 1, t_ms: 3_000 },
    { kind: "ipc", events: 8, bytes: 6_000, t_ms: 4_000 },
    { kind: "mark", name: "measure_start", t_ms: 24_000, unix_ms: 1 },
    { kind: "ipc", events: 8, bytes: 6_000, t_ms: 26_000 },
    { kind: "audio", event: "first_pcm", track_id: 2, t_ms: 199_500 },
    { kind: "ipc", events: 13, bytes: 8_000, t_ms: 200_000 },
    { kind: "ipc", events: 15, bytes: 9_000, t_ms: 204_000 },
    { kind: "ipc", events: 15, bytes: 9_000, t_ms: 600_000 },
  ]);
  const metrics = metricsFor(readRuns([file])[0]);
  assert.equal(metrics.ipc_idle_events, 0);
  assert.ok(metrics.ipc_events_per_min > 0);
});
test("page counter rows become per-minute rates from the measure_start mark", () => {
  const page = (t_ms, label, n, animations) => ({
    kind: "ui_metrics",
    t_ms,
    metrics: {
      page: {
        label,
        style_recalcs: 100 + n,
        layouts: 50 + n / 2,
        script_s: 1 + n / 1000,
        task_s: 2 + n / 100,
        js_heap_bytes: (40 + n / 10) * 1048576,
        animations,
      },
    },
  });
  const file = runFile([
    { kind: "session", run_id: "S11-1", scenario: "S11" },
    page(0, "start", 0, []),
    { kind: "mark", name: "measure_start", t_ms: 10_000, unix_ms: 1 },
    page(10_000, "measure_start", 20, []),
    page(130_000, "end", 260, ["spin img.disc"]),
  ]);
  const metrics = metricsFor(readRuns([file])[0]);
  // 240 recalcs over the 2 min after the mark; the start row is outside it.
  assert.equal(metrics.page_style_per_min, 120);
  assert.equal(metrics.page_layouts_per_min, 60);
  assert.ok(Math.abs(metrics.page_script_ms_per_min - 120) < 1e-9);
  assert.ok(Math.abs(metrics.page_task_ms_per_min - 1200) < 1e-9);
  assert.equal(metrics.js_heap_max_mb, 66);
  assert.equal(metrics.animations_max, 1);
  // No rows (an older driver): nothing measured, nothing fabricated.
  assert.deepEqual(pageMetrics([]), {});
});

test("metricsTable lists median and worst per metric", () => {
  const runs = [1, 3, 2].map((v, i) => ({
    id: `S11-${i}`,
    scenario: "S11",
    lines: [
      { kind: "memory", mb: 500 + v * 10, t_ms: 0 },
      { kind: "memory", mb: 500, t_ms: 1000 },
    ],
  }));
  const aggregated = [...aggregate(runs).values()].map((m) => ({ scenario: m.scenario, metrics: m }));
  const lines = metricsTable(aggregated);
  assert.equal(lines[0], "S11 (3 run(s))  median / worst");
  assert.ok(lines.some((l) => /^\s+memory_max_mb\s+520 \/ 530$/.test(l)), lines.join("\n"));
  assert.ok(!lines.some((l) => l.includes("_median ")), "no derived keys");
});
test("S16's three runs: which play the library and which run the job", () => {
  assert.deepEqual(s16Plan("S16"), { local: false, analysing: true });
  assert.deepEqual(s16Plan("S16-local"), { local: true, analysing: true });
  assert.deepEqual(s16Plan("S16-local-off"), { local: true, analysing: false });
  assert.equal(s16Plan("S4"), null);
  assert.equal(S16_MIN_TRACK_SECS, 240);
});

test("S16's budgets are the same for its three runs", () => {
  const budgets = JSON.parse(readFileSync(new URL("./budgets.json", import.meta.url), "utf8"));
  const expected = [
    { metric: "advance_max_gap_ms", max: 100 },
    { metric: "underrun_count", max: 0, required: true },
    { metric: "long_task_max_ms", max: 100 },
  ];
  for (const scenario of S16_SCENARIOS) assert.deepEqual(budgets[scenario], expected, scenario);
});

test("S16 refuses short tracks and takes the library's first long playable ones", () => {
  const row = (track, duration_secs, extra = {}) => ({ track, title: track, artist: "A", duration_secs, ...extra });
  const rows = [row("local:a", 100), row("local:b", 240), row("local:c", 500, { available: false }), row("local:d", 300), row("local:e", 250)];
  assert.deepEqual(longRows(rows, 2).map((r) => r.track), ["local:b", "local:d"]);
  assert.deepEqual(longRows(rows, 5).map((r) => r.track), ["local:b", "local:d", "local:e"]);
  const long = [{ track_id: "tidal:1", duration_secs: 254 }];
  assert.equal(requireLongTracks("S16", long), long);
  assert.throws(() => requireLongTracks("S16", [...long, { track_id: "tidal:2", duration_secs: 239 }]), /tidal:2 \(239 s\)/);
  assert.throws(() => requireLongTracks("S16", [{ track_id: "tidal:3" }]), /tidal:3/);
  assert.deepEqual(localQueueItem(row("local:b", 240, { album: "B", art: "local:x", artists: [{ ref: "local:r", name: "A" }], album_ref: "local:al" })), {
    track_id: "local:b",
    title: "local:b",
    artist: "A",
    album: "B",
    duration_secs: 240,
    cover: "local:x",
    artist_refs: [{ ref: "local:r", name: "A" }],
    album_id: "local:al",
  });
  assert.deepEqual(localQueueItem(row("local:z", 241)).artist_refs, []);
});

test("an S16 run counts only when the job did what the run is for", () => {
  const status = (analysed, failed, total, paused_reason = null) => ({ analysed, failed, total, paused_reason });
  assert.equal(analysisOutcome("S16", status(10, 1, 500), status(60, 1, 500)), 50);
  assert.equal(analysisOutcome("S16-local", status(0, 0, 500), status(0, 3, 500)), 3);
  assert.throws(() => analysisOutcome("S16", status(10, 0, 500), status(10, 0, 500)), /analysed nothing/);
  assert.throws(() => analysisOutcome("S16-local", status(0, 0, 500), status(0, 0, 500, "drive")), /leaves to playback.*drive_class/);
  assert.throws(() => analysisOutcome("S16", status(10, 0, 60), status(58, 2, 60)), /ran out/);
  assert.equal(analysisOutcome("S16-local-off", status(4, 0, 500), status(4, 0, 500, "perf")), 0);
  assert.throws(() => analysisOutcome("S16-local-off", status(4, 0, 500), status(5, 0, 500)), /job-off/);
});

test("buffering is counted from the first audio on, and only where the app records it", () => {
  const lines = [
    { kind: "session", run_id: "S16-local-1", scenario: "S16-local" },
    { kind: "probe", name: "buffering", t_ms: 100 },
    { kind: "mark", name: "measure_start", t_ms: 1000, unix_ms: 1 },
    { kind: "buffering", on: true, t_ms: 1100 },
    { kind: "buffering", on: false, t_ms: 1140 },
    { kind: "audio", event: "first_pcm", track_id: "local:a", t_ms: 1150 },
    { kind: "buffering", on: true, t_ms: 5000 },
    { kind: "buffering", on: false, t_ms: 5600 },
    { kind: "buffering", on: true, t_ms: 9000 },
    { kind: "memory", mb: 300, t_ms: 9500 },
  ];
  const metrics = metricsFor(readRuns([runFile(lines)])[0]);
  // The wait before the first audio is the start; the last one is still open at the end.
  assert.equal(metrics.buffering_count, 2);
  assert.equal(metrics.buffering_ms, 1100);
  const clean = metricsFor(readRuns([runFile(lines.filter((l) => l.kind !== "buffering"))])[0]);
  assert.equal(clean.buffering_count, 0);
  const unrecorded = metricsFor(readRuns([runFile(lines.filter((l) => l.kind !== "probe"))])[0]);
  assert.equal(unrecorded.buffering_count, undefined);
  assert.equal(bufferingMetrics([{ kind: "mark", name: "first_paint", t_ms: 1 }]), null);
});

test("thread priorities are summed up for the read-ahead threads and the analysis job", () => {
  const thread = (tid, name, io_priority, cpu_priority = 0) => ({ kind: "thread", tid, name, io_priority, cpu_priority, t_ms: 10 });
  const rows = [
    thread(1, "oxitide-readahead", 2),
    thread(2, "oxitide-readahead", 2),
    thread(2, "oxitide-readahead", null, -1),
    thread(3, "oxitide-analysis", 0, 0),
    thread(4, "oxitide-analysis-helper", 2),
  ];
  assert.deepEqual(threadMetrics(rows), {
    reader_threads: 2,
    reader_io_priority_min: 2,
    reader_io_priority_max: 2,
    reader_cpu_priority_min: -1,
    reader_cpu_priority_max: 0,
    analysis_job_threads: 1,
    analysis_job_io_priority_min: 0,
    analysis_job_io_priority_max: 0,
    analysis_job_cpu_priority_min: 0,
    analysis_job_cpu_priority_max: 0,
  });
  assert.deepEqual(threadMetrics([]), {});
  const run = metricsFor(readRuns([runFile([
    { kind: "session", run_id: "S16-1", scenario: "S16" },
    ...rows,
    { kind: "mark", name: "measure_start", t_ms: 1000, unix_ms: 1 },
    { kind: "ui_metrics", t_ms: 2000, metrics: { s16: { analysed: 42 } } },
  ])])[0]);
  assert.equal(run.reader_io_priority_max, 2, "a row before measure_start counts");
  assert.equal(run.s16_analysed_tracks, 42);
});

test("an S16 run records the class and seek penalty of the drives it played from", () => {
  const drive = (track_id, cls, seek_penalty, same_drive_yields) => ({
    kind: "drive",
    track_id,
    class: cls,
    seek_penalty,
    same_drive_yields,
    t_ms: 2000,
  });
  // An external SSD: read beside playback. The two threads may both look one track up.
  assert.deepEqual(
    driveMetrics([
      drive("local:a", "external_disk", "none", false),
      drive("local:a", "external_disk", "none", false),
      drive("local:b", "external_disk", "none", false),
    ]),
    { drive_class: "external_disk", drive_seek_penalty: "none", drive_tracks: 2, drive_yield_tracks: 0 },
  );
  // A bridge that does not answer, and a track with no volume.
  assert.deepEqual(
    driveMetrics([drive("local:a", "external_disk", "unknown", true), drive("local:b", null, null, null)]),
    { drive_class: "external_disk+none", drive_seek_penalty: "unknown", drive_tracks: 2, drive_yield_tracks: 1 },
  );
  // An internal drive carries no seek penalty.
  assert.deepEqual(driveMetrics([drive("local:a", "internal", null, false)]), {
    drive_class: "internal",
    drive_tracks: 1,
    drive_yield_tracks: 0,
  });
  assert.deepEqual(driveMetrics([]), {});

  // Through metricsFor, the aggregate and the --metrics table.
  const runs = ["none", "none", "unknown"].map((penalty, i) => ({
    id: `S16-local-${i}`,
    scenario: "S16-local",
    lines: [
      { kind: "session", run_id: `S16-local-${i}`, scenario: "S16-local" },
      { kind: "mark", name: "measure_start", t_ms: 1000, unix_ms: 1 },
      drive("local:a", "external_disk", penalty, penalty !== "none"),
    ],
  }));
  assert.equal(metricsFor(runs[0]).drive_class, "external_disk");
  assert.equal(metricsFor(runs[0]).drive_seek_penalty, "none");
  const aggregated = [...aggregate(runs).values()].map((m) => ({ scenario: m.scenario, metrics: m }));
  assert.equal(aggregated[0].metrics.drive_class, "external_disk");
  assert.equal(aggregated[0].metrics.drive_seek_penalty, "none | unknown");
  assert.equal(aggregated[0].metrics.drive_yield_tracks, 1, "the worst run");
  const lines = metricsTable(aggregated);
  assert.ok(lines.some((l) => /^\s+drive_class\s+external_disk$/.test(l)), lines.join("\n"));
  assert.ok(lines.some((l) => /^\s+drive_seek_penalty\s+none \| unknown$/.test(l)), lines.join("\n"));
  assert.ok(lines.some((l) => /^\s+drive_yield_tracks\s+0 \/ 1$/.test(l)), lines.join("\n"));
  assert.ok(!lines.some((l) => /^\s+scenario\s/.test(l)), lines.join("\n"));
  // A budget check is not moved by the named answers.
  assert.deepEqual(evaluate(aggregated, { "S16-local": [] }), { ok: true, results: [] });
});

test("an S16 run records whether the user marked the drive to be read beside playback (T51)", () => {
  const drive = (track_id, cls, seek_penalty, marked, same_drive_yields) => ({
    kind: "drive",
    track_id,
    class: cls,
    seek_penalty,
    marked,
    same_drive_yields,
    t_ms: 2000,
  });
  // A bridge that does not answer, marked by the user: read beside playback.
  assert.deepEqual(driveMetrics([drive("local:a", "external_disk", "unknown", true, false)]), {
    drive_class: "external_disk",
    drive_marked: "yes",
    drive_seek_penalty: "unknown",
    drive_tracks: 1,
    drive_yield_tracks: 0,
  });
  // Unmarked, then marked mid-run; a track with no volume says nothing about a mark.
  assert.deepEqual(
    driveMetrics([
      drive("local:a", "external_disk", "incurs", false, true),
      drive("local:b", "external_disk", "incurs", true, false),
      drive("local:c", null, null, null, null),
    ]),
    {
      drive_class: "external_disk+none",
      drive_marked: "no+yes",
      drive_seek_penalty: "incurs",
      drive_tracks: 3,
      drive_yield_tracks: 1,
    },
  );
  // Rows from before T51 carry no mark: none is made up.
  const older = { kind: "drive", track_id: "local:a", class: "internal", seek_penalty: null, same_drive_yields: false };
  assert.equal(driveMetrics([older]).drive_marked, undefined);

  // Listed beside drive_class in the --metrics table.
  const runs = [true, false].map((marked, i) => ({
    id: `S16-local-${i}`,
    scenario: "S16-local",
    lines: [
      { kind: "session", run_id: `S16-local-${i}`, scenario: "S16-local" },
      { kind: "mark", name: "measure_start", t_ms: 1000, unix_ms: 1 },
      drive("local:a", "external_disk", "unknown", marked, !marked),
    ],
  }));
  const aggregated = [...aggregate(runs).values()].map((m) => ({ scenario: m.scenario, metrics: m }));
  assert.equal(aggregated[0].metrics.drive_marked, "yes | no");
  const lines = metricsTable(aggregated);
  const at = (pattern) => lines.findIndex((l) => pattern.test(l));
  assert.equal(at(/^\s+drive_marked\s+yes \| no$/), at(/^\s+drive_class\s/) + 1, lines.join("\n"));
});

test("S18's edits never grow the queue past its 1,000 items and only touch items past the current one", () => {
  const plan = s18Plan();
  assert.equal(plan.length, S18_EDITS);
  const kinds = new Set(plan.map((e) => e.kind));
  assert.deepEqual([...kinds].sort(), ["add", "jump", "move", "play_next", "remove"]);
  let current = 0;
  let length = S18_ITEMS;
  for (const edit of plan) {
    if (edit.kind === "remove") {
      assert.ok(edit.index > current && edit.index < length, JSON.stringify(edit));
      length -= 1;
    } else if (edit.kind === "play_next" || edit.kind === "add") {
      length += 1;
    } else if (edit.kind === "move") {
      assert.ok(edit.from > current && edit.from < length, JSON.stringify(edit));
      assert.ok(edit.to > current && edit.to < length && edit.to !== edit.from, JSON.stringify(edit));
    } else {
      assert.ok(edit.start > current && edit.start < length, JSON.stringify(edit));
      current = edit.start;
    }
    assert.ok(length <= S18_ITEMS, `the queue grew to ${length}`);
    assert.equal(edit.length, length);
    assert.equal(edit.current, current);
  }
  // The last edit changes the cloud queue, so the sync is timed from it.
  assert.equal(plan.at(-1).kind, "move");
  // Added items are TIDAL items the queue did not have.
  const added = plan.filter((e) => e.id !== undefined).map((e) => s18Item(e.id).track_id);
  assert.equal(new Set(added).size, added.length);
  assert.ok(added.every((id) => /^tidal:9001\d{5}$/.test(id)));
});

test("S18's sync time and what makes a run worthless", () => {
  assert.equal(s18SyncMs(1_000, 1_450), 450);
  assert.equal(s18SyncMs(1_000, 900), 0);
  assert.equal(s18SyncMs(null, 900), null);
  assert.equal(s18SyncMs(1_000, null), null);
  assert.match(s18StatusProblem(null), /perf-cast/);
  const fine = { foreign_auth: 0, unexpected: 0 };
  assert.equal(s18StatusProblem(fine), null);
  assert.match(s18StatusProblem({ ...fine, foreign_auth: 1 }), /placeholder token/);
  assert.match(s18StatusProblem({ ...fine, unexpected: 2 }), /route/);
});

test("an S18 run reports its sync and the fake's counts, and fails without them", () => {
  const run = (extra) => ({
    id: "S18-1",
    scenario: "S18",
    lines: [
      { kind: "session", run_id: "S18-1", scenario: "S18" },
      { kind: "probe", name: "cast_fake", marker: "m", t_ms: 500 },
      { kind: "mark", name: "measure_start", t_ms: 1000, unix_ms: 1 },
      { kind: "ui_metrics", t_ms: 2000, metrics: { long_tasks: { count: 1, max_ms: 60 } } },
      ...extra,
    ],
  });
  const synced = metricsFor(
    run([
      {
        kind: "ui_metrics",
        t_ms: 20_000,
        metrics: { s18: { cast_sync_ms: 420, requests: 70, edit_requests: 45, device_commands: 80, stale: 0, edits: 50 } },
      },
    ]),
  );
  assert.equal(synced.cast_fake, 1);
  assert.equal(synced.cast_sync_ms, 420);
  assert.equal(synced.cast_requests, 70);
  assert.equal(synced.cast_edit_requests, 45);
  assert.equal(synced.cast_device_commands, 80);
  assert.equal(synced.cast_stale_writes, 0);
  assert.deepEqual(s18Metrics({ cast_sync_ms: null, requests: 3 }), { cast_requests: 3 });

  const budgets = JSON.parse(readFileSync(new URL("./budgets.json", import.meta.url), "utf8"));
  assert.deepEqual(budgets.S18, [
    { metric: "long_task_max_ms", max: 100 },
    { metric: "cast_sync_ms", required: true },
  ]);
  const check = (runs) =>
    evaluate(
      [...aggregate(runs).values()].map((m) => ({ scenario: m.scenario, metrics: m })),
      budgets,
    );
  const ok = check([run([{ kind: "ui_metrics", t_ms: 20_000, metrics: { s18: { cast_sync_ms: 420 } } }])]);
  assert.equal(ok.ok, true);
  const presence = ok.results.find((r) => r.metric === "cast_sync_ms");
  assert.equal(presence.bound, "measured");
  assert.equal(presence.max, "");
  // A run that never synced (or ran an exe without the fake) has no row: it fails.
  const none = check([run([])]);
  assert.equal(none.ok, false);
  assert.equal(none.results.find((r) => r.metric === "cast_sync_ms").status, "fail");
});

/// A socket that answers what the test tells it to.
function fakeSocket() {
  const target = new EventTarget();
  const sent = [];
  return {
    sent,
    closed: false,
    addEventListener: (...args) => target.addEventListener(...args),
    send: (text) => sent.push(JSON.parse(text)),
    close() {
      this.closed = true;
    },
    answer: (msg) => target.dispatchEvent(new MessageEvent("message", { data: JSON.stringify(msg) })),
    drop: () => target.dispatchEvent(new Event("close")),
  };
}
const timers = () => process.getActiveResourcesInfo().filter((name) => name === "Timeout").length;

test("the driver's commands leave no timer behind, answered or not", async () => {
  const before = timers();
  const ws = fakeSocket();
  const channel = commandChannel(ws);
  const answered = channel.send("Runtime.enable");
  const refused = channel.send("Runtime.evaluate", { expression: "1" });
  assert.deepEqual(ws.sent.map((m) => [m.id, m.method]), [[1, "Runtime.enable"], [2, "Runtime.evaluate"]]);
  assert.equal(timers(), before + 2);
  ws.answer({ id: 1, result: { ok: true } });
  ws.answer({ id: 2, error: { message: "no such page" } });
  ws.answer({ id: 9, result: {} });
  assert.deepEqual(await answered, { ok: true });
  await assert.rejects(refused, /no such page/);
  assert.equal(timers(), before);
  // perf_quit: the page goes away before it answers, which must not cost the timeout.
  const quit = channel.send("Runtime.evaluate");
  assert.equal(timers(), before + 1);
  ws.drop();
  await assert.rejects(quit, /page went away/);
  assert.equal(timers(), before);
  void channel.send("Runtime.evaluate").catch(() => {});
  channel.close();
  assert.equal(timers(), before);
  assert.equal(ws.closed, true);
});

test("a command without an answer times out by name", async () => {
  const channel = commandChannel(fakeSocket(), { timeoutMs: 5 });
  await assert.rejects(channel.send("Page.enable"), /Page\.enable timed out/);
});

test("the fast soak makes the 2 h soak's track changes, closer together, under the same limits", () => {
  const long = soakPlan("S9");
  const fast = soakPlan("S9-fast");
  assert.equal(long.endMs / long.paceMs, 160);
  assert.equal(fast.changes, 160);
  assert.equal((fast.changes * fast.paceMs) / 60_000, 40);
  assert.equal(soakDone(fast, 159, Infinity), false);
  assert.equal(soakDone(fast, 160, 0), true);
  assert.equal(soakDone(long, 1000, 119 * 60_000), false);
  assert.equal(soakDone(long, 0, 120 * 60_000), true);
  // A driver flag that is missing or not a number keeps the scenario's own value.
  assert.deepEqual(soakPlan("S9", { minutes: NaN, paceSeconds: NaN }), long);
  assert.equal(soakPlan("S9-fast", { minutes: 5 }).endMs, 300_000);
  assert.equal(soakPlan("S9", { paceSeconds: 6 }).paceMs, 6000);
  const budgets = JSON.parse(readFileSync(new URL("./budgets.json", import.meta.url), "utf8"));
  assert.deepEqual(budgets["S9-fast"], budgets.S9);
});

test("S8 leaves a track once it is stored, and does not wait for one that never is", () => {
  assert.equal(cacheSettled({ pending_bytes: 10, used_bytes: 500 }, 100, 60_000), false);
  assert.equal(cacheSettled({ pending_bytes: 0, used_bytes: 500 }, 100, 0), true);
  // Playing, but the download has not begun yet.
  assert.equal(cacheSettled({ pending_bytes: 0, used_bytes: 100 }, 100, 500), false);
  assert.equal(cacheSettled({ pending_bytes: 0, used_bytes: 100 }, 100, 15_000), true);
});
