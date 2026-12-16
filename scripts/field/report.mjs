// Reads the Preview field log back (plan
// docs/superpowers/plans/2026-11-30-v2-preview-field-log.md, FL-D8): the
// JSONL rows `field_log.rs` writes under <logs>/field/ plus the daily text
// logs beside them, and prints what a test session showed: sessions and
// crashes, startup, playback (time to first sound, gaps, underruns, cache),
// resources by state, UI long frames and errors, slow or failed commands,
// grouped warnings, and every "Mark a problem" with what surrounded it.
//
//   node scripts/field/report.mjs [--dir <logs>] [--days n | --since YYYY-MM-DD] [--dev] [--json]
//
// <logs> defaults to the preview's logs folder. Dev runs (`app:dev`, whose
// session row says `debug: true`) share that folder; they are left out unless
// `--dev` is given, since their reloads, stops and half-edited pages are not
// the installed build's. Field numbers are not gate evidence (they come from
// a busy desktop); they say where to look, and the perf harness measures it
// (docs/agents/perf.md).

import { existsSync, readdirSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
/// A marker's window: this long before it and after it.
export const MARKER_BEFORE_MS = 2 * MINUTE;
export const MARKER_AFTER_MS = 1 * MINUTE;
/// Gaps at least this long between tracks are listed as audible.
const AUDIBLE_GAP_MS = 100;
/// Samples further apart than this are not one interval (the PC slept).
const MAX_SAMPLE_GAP_MS = 5 * MINUTE;
/// A visible window whose sample saw input this recently was being used that
/// minute (hover and scrolling cost the webview CPU an idle page does not).
export const IN_USE_S = 60;

export function defaultLogsDir(platform = process.platform, env = process.env) {
  if (platform === "win32") return join(env.APPDATA ?? join(homedir(), "AppData", "Roaming"), "OxiTide Preview", "logs");
  return join(env.XDG_CONFIG_HOME ?? join(homedir(), ".config"), "oxitidepreview", "logs");
}

// ---- Reading --------------------------------------------------------------

/// JSONL text to rows; unreadable lines are counted, not fatal (a crash can
/// cut the last line).
export function parseRows(text) {
  const rows = [];
  let bad = 0;
  for (const line of text.split("\n")) {
    if (!line.trim()) continue;
    try {
      const row = JSON.parse(line);
      if (row && typeof row.t === "number" && typeof row.kind === "string") rows.push(row);
      else bad += 1;
    } catch {
      bad += 1;
    }
  }
  return { rows, bad };
}

/// `tracing` fmt lines (`2026-11-30T12:34:56.789012Z  WARN target: message`)
/// to `{ t, level, text }`. Continuation lines join the line before.
export function parseTextLog(text) {
  const lines = [];
  const head = /^(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?Z)\s+(TRACE|DEBUG|INFO|WARN|ERROR)\s+(.*)$/;
  for (const raw of text.split("\n")) {
    const line = raw.replace(/\x1b\[[0-9;]*m/g, "").trimEnd();
    if (!line) continue;
    const m = head.exec(line);
    if (m) {
      lines.push({ t: Date.parse(m[1]), level: m[2], text: m[3] });
    } else if (lines.length) {
      lines[lines.length - 1].text += ` | ${line.trim()}`;
    }
  }
  return lines;
}

export function readLogs(dir) {
  const fieldDir = join(dir, "field");
  let rows = [];
  let bad = 0;
  if (existsSync(fieldDir)) {
    for (const name of readdirSync(fieldDir).filter((n) => /^field-\d{4}-\d{2}-\d{2}\.jsonl$/.test(n)).sort()) {
      const parsed = parseRows(readFileSync(join(fieldDir, name), "utf8"));
      rows = rows.concat(parsed.rows);
      bad += parsed.bad;
    }
  }
  let text = [];
  if (existsSync(dir)) {
    for (const name of readdirSync(dir).filter((n) => n.endsWith(".log")).sort()) {
      text = text.concat(parseTextLog(readFileSync(join(dir, name), "utf8")));
    }
  }
  rows.sort((a, b) => a.t - b.t);
  text.sort((a, b) => a.t - b.t);
  return { rows, text, bad };
}

// ---- Numbers --------------------------------------------------------------

export function quantile(values, q) {
  if (!values.length) return null;
  const sorted = [...values].sort((a, b) => a - b);
  const at = Math.min(sorted.length - 1, Math.max(0, Math.ceil(q * sorted.length) - 1));
  return sorted[at];
}

function stats(values) {
  return {
    n: values.length,
    p50: quantile(values, 0.5),
    p95: quantile(values, 0.95),
    max: values.length ? Math.max(...values) : null,
  };
}

function groupBy(items, key) {
  const groups = new Map();
  for (const item of items) {
    const k = key(item);
    if (!groups.has(k)) groups.set(k, []);
    groups.get(k).push(item);
  }
  return groups;
}

/// Digits and hex runs become `#`, so the same warning about different
/// tracks or ports groups together.
export function normalize(message) {
  return String(message ?? "")
    .replace(/\b[0-9a-f]{8,}\b/gi, "#")
    .replace(/\d+(\.\d+)?/g, "#")
    .slice(0, 160);
}

/// A WARN/ERROR row bridged from the `log` crate as written before
/// 2026-12-02: target `log`, with its origin in ` log.*=` fields (the file a
/// build machine's path). Its real target, and the message without them.
export function cleanLogRow(row) {
  if (row.kind !== "log" || typeof row.message !== "string" || !row.message.includes(" log.")) return row;
  const target = / log\.target=(\S+)/.exec(row.message)?.[1];
  const message = row.message.replace(/ log\.(target|module_path|file|line)=\S+/g, "");
  return { ...row, target: target ?? row.target, message };
}

/// The sessions whose session row says they were dev runs (`debug: true`).
export function devSessions(rows) {
  return new Set(rows.filter((r) => r.kind === "session" && r.debug === true).map((r) => r.s));
}

/// The rows without the dev runs' (2026-12-16 review: dev runs made up most
/// of the "crashes" and every script error), and how many of those sessions
/// had rows from `from` on.
export function withoutDevRuns(rows, from = -Infinity) {
  const dev = devSessions(rows);
  const inRange = new Set(rows.filter((r) => dev.has(r.s) && r.t >= from).map((r) => r.s));
  return { rows: rows.filter((r) => !dev.has(r.s)), left_out: inRange.size };
}

/// A session that ended during startup while a second launch was handed to
/// a running copy: the running one has a `second_launch` row (from
/// 2026-12-02), or, in older logs, was simply running then.
const HANDOFF_WINDOW_MS = 30_000;

/// How a session without an exit row ended, as far as the rows tell.
function sessionEnding(info, all) {
  if (info.exit) return "exit";
  if (info.isLast) return "running or crashed";
  if (!info.samples) {
    const others = all.filter((o) => o.s !== info.s);
    const handedOff = others.some((o) => o.secondLaunches.some((t) => t >= info.start - HANDOFF_WINDOW_MS && t <= info.end + HANDOFF_WINDOW_MS));
    if (handedOff) return "second launch, handed to the running copy";
    if (others.some((o) => o.start < info.start && o.end > info.end)) return "ended during startup while another copy ran (likely a second launch)";
    return "ended during startup (killed, crashed, or an install)";
  }
  return "crashed or killed";
}

// ---- The summary ----------------------------------------------------------

export function summarize(rows, text = []) {
  rows = rows.map(cleanLogRow);
  const bySession = groupBy(rows, (r) => r.s ?? "?");
  const lastSession = rows.length ? rows[rows.length - 1].s : null;
  const infos = [...bySession].map(([s, list]) => {
    const start = list.find((r) => r.kind === "session");
    return {
      s,
      version: start?.version ?? null,
      dev: start?.debug === true,
      start: start?.t ?? list[0].t,
      end: list[list.length - 1].t,
      exit: list.some((r) => r.kind === "exit"),
      samples: list.some((r) => r.kind === "sample"),
      secondLaunches: list.filter((r) => r.kind === "second_launch").map((r) => r.t),
      isLast: s === lastSession,
    };
  });
  const sessions = infos.map((info) => ({
    s: info.s,
    version: info.version,
    dev: info.dev,
    start: info.start,
    end: info.end,
    hours: (info.end - info.start) / HOUR,
    ending: sessionEnding(info, infos),
  }));

  const marks = groupBy(rows.filter((r) => r.kind === "mark" && typeof r.since_start_ms === "number"), (r) => r.name);
  const startup = [...marks].map(([name, list]) => ({ name, ...stats(list.map((r) => r.since_start_ms)) }));
  startup.sort((a, b) => (a.p50 ?? 0) - (b.p50 ?? 0));

  const audio = rows.filter((r) => r.kind === "audio");
  const ttfsRows = rows.filter((r) => r.kind === "ttfs");
  const advances = audio.filter((r) => r.event === "advance" && typeof r.gap_ms === "number");
  const underruns = audio.filter((r) => r.event === "underrun");
  const hits = audio.filter((r) => r.event === "cache_hit").length;
  const misses = audio.filter((r) => r.event === "cache_miss").length;
  const slowStarts = [...ttfsRows]
    .sort((a, b) => b.ms - a.ms)
    .slice(0, 5)
    .map((row) => ({ t: row.t, ms: row.ms, track: row.track, stages: stagesBefore(audio, row) }));
  const playback = {
    ttfs: stats(ttfsRows.map((r) => r.ms)),
    slowStarts,
    gaps: stats(advances.map((r) => r.gap_ms)),
    audibleGaps: advances.filter((r) => r.gap_ms >= AUDIBLE_GAP_MS).map((r) => ({ t: r.t, gap_ms: r.gap_ms, track: r.track })),
    underruns: underruns.reduce((sum, r) => sum + (r.count ?? 1), 0),
    underrunTracks: [...groupBy(underruns, (r) => r.track)].map(([track, list]) => ({ track, count: list.reduce((s, r) => s + (r.count ?? 1), 0) })),
    cache: { hits, misses, hitRate: hits + misses ? hits / (hits + misses) : null },
  };

  const resources = resourceSummary(bySession);
  resources.disk = diskSummary(rows.filter((r) => r.kind === "disk"));

  const ui = {
    longFrames: [...groupBy(rows.filter((r) => r.kind === "long_frame"), (r) => r.route || "?")]
      .map(([route, list]) => ({
        route,
        ...stats(list.map((r) => r.ms ?? 0)),
        topScript: mostCommon(list.map((r) => r.script).filter(Boolean)),
      }))
      .sort((a, b) => b.n - a.n),
    scriptErrors: groupRows(rows.filter((r) => r.kind === "js_error" || r.kind === "rejection"), (r) => `${r.kind}: ${r.message}`),
    failedCommands: groupRows(rows.filter((r) => r.kind === "invoke_error"), (r) => `${r.command}: ${normalize(r.message)}`),
    slowCommands: [...groupBy(rows.filter((r) => r.kind === "invoke_slow"), (r) => r.command)]
      .map(([command, list]) => ({ command, ...stats(list.map((r) => r.ms ?? 0)), routes: [...new Set(list.map((r) => r.route).filter(Boolean))] }))
      .sort((a, b) => b.n - a.n),
  };

  const logs = rows.filter((r) => r.kind === "log");
  const problems = groupRows(logs, (r) => `${r.level} ${r.target}: ${normalize(r.message)}`);
  const dropped = logs.reduce((sum, r) => sum + (r.dropped_before ?? 0), 0);

  const notes = new Map(rows.filter((r) => r.kind === "marker_note").map((r) => [`${r.s}:${r.id}`, r.note]));
  const markers = rows
    .filter((r) => r.kind === "marker")
    .map((m) => ({
      t: m.t,
      s: m.s,
      id: m.id,
      source: m.source,
      route: m.route ?? null,
      note: notes.get(`${m.s}:${m.id}`) ?? null,
      ctx: m.ctx ?? null,
      mem_mb: m.mem_mb ?? null,
      rows: rows.filter((r) => r !== m && r.kind !== "marker_note" && r.t >= m.t - MARKER_BEFORE_MS && r.t <= m.t + MARKER_AFTER_MS),
      text: text.filter((l) => l.t >= m.t - MARKER_BEFORE_MS && l.t <= m.t + MARKER_AFTER_MS),
    }));

  return {
    range: rows.length ? { from: rows[0].t, to: rows[rows.length - 1].t } : null,
    sessions,
    startup,
    playback,
    resources,
    ui,
    problems,
    droppedProblemRows: dropped,
    markers,
  };
}

/// The audio milestones of the play a TTFS row ended, as ms before first PCM.
function stagesBefore(audio, ttfs) {
  const stages = {};
  for (const row of audio) {
    if (row.track !== ttfs.track || row.t > ttfs.t || ttfs.t - row.t > 30_000) continue;
    if (["resolve_start", "decode_start", "info_ready", "output_opened", "cache_hit", "cache_miss"].includes(row.event)) {
      stages[row.event] = ttfs.t - row.t;
    }
  }
  return stages;
}

function mostCommon(values) {
  const counts = new Map();
  for (const v of values) counts.set(v, (counts.get(v) ?? 0) + 1);
  let best = null;
  for (const [v, n] of counts) if (!best || n > best.n) best = { value: v, n };
  return best?.value ?? null;
}

function groupRows(rows, key) {
  return [...groupBy(rows, key)]
    .map(([k, list]) => ({ key: k, count: list.length, first: list[0].t, last: list[list.length - 1].t, example: list[list.length - 1] }))
    .sort((a, b) => b.count - a.count);
}

/// Memory peaks and growth per session; CPU % of one core and IPC rate per
/// state, from consecutive samples of one session.
function resourceSummary(bySession) {
  const memory = [];
  const intervals = [];
  const counts = [];
  for (const [s, list] of bySession) {
    const samples = list.filter((r) => r.kind === "sample");
    // Threads and handles of the app process (from 2026-12-02): a count that
    // only climbs over hours is a leak.
    for (const key of ["app_handles", "app_threads"]) {
      const seen = samples.filter((r) => typeof r[key] === "number");
      if (seen.length < 2) continue;
      const first = seen[0];
      const last = seen[seen.length - 1];
      const hours = (last.t - first.t) / HOUR;
      counts.push({
        s,
        what: key === "app_handles" ? "handles" : "threads",
        first: first[key],
        last: last[key],
        max: Math.max(...seen.map((r) => r[key])),
        hours,
        per_hour: hours >= 1 ? (last[key] - first[key]) / hours : null,
      });
    }
    const mem = samples.filter((r) => typeof r.mem_mb === "number");
    if (mem.length) {
      const first = mem[0];
      const last = mem[mem.length - 1];
      const hours = (last.t - first.t) / HOUR;
      memory.push({
        s,
        peak_mb: Math.max(...mem.map((r) => r.mem_mb)),
        private_peak_mb: Math.max(...mem.map((r) => r.private_mb ?? 0)) || null,
        first_mb: first.mem_mb,
        last_mb: last.mem_mb,
        hours,
        // Only meaningful over an hour or more.
        mb_per_hour: hours >= 1 ? (last.mem_mb - first.mem_mb) / hours : null,
      });
    }
    for (let i = 1; i < samples.length; i++) {
      const a = samples[i - 1];
      const b = samples[i];
      const dt = b.t - a.t;
      if (dt <= 0 || dt > MAX_SAMPLE_GAP_MS) continue;
      const clock = (row, part) => row[`${part}_cycle_ms`] ?? row[`${part}_cpu_ms`];
      const pct = (part) => {
        const x = clock(a, part);
        const y = clock(b, part);
        return typeof x === "number" && typeof y === "number" ? ((y - x) / dt) * 100 : null;
      };
      // A counter that went down belongs to a process that restarted.
      const rate = (key) => {
        const x = a[key];
        const y = b[key];
        return typeof x === "number" && typeof y === "number" && y >= x ? ((y - x) / dt) * MINUTE : null;
      };
      const mbPerMin = (key) => {
        const r = rate(key);
        return r === null ? null : r / (1024 * 1024);
      };
      // The state at the end of the interval describes most of it; library
      // work (a scan, the audio analysis) is named so its CPU is not read as
      // the player's.
      const ctx = b.ctx ?? {};
      const busy = Array.isArray(ctx.busy) && ctx.busy.length ? ` + ${ctx.busy.map((w) => w.replace("_", " ")).join(", ")}` : "";
      // A visible window, from 2026-12-16: used this minute or left alone.
      const use = !ctx.hidden && typeof ctx.input_idle_s === "number" ? (ctx.input_idle_s < IN_USE_S ? ", in use" : ", left alone") : "";
      const state = `${ctx.status ?? "unknown"}${ctx.hidden ? ", hidden" : use}${busy}`;
      intervals.push({
        state,
        app_pct: pct("app"),
        web_pct: pct("web"),
        ipc_per_min: rate("ipc_events"),
        read_mb_per_min: mbPerMin("app_io_read"),
        write_mb_per_min: mbPerMin("app_io_write"),
        other_mb_per_min: mbPerMin("app_io_other"),
      });
    }
  }
  const byState = [...groupBy(intervals, (i) => i.state)].map(([state, list]) => {
    const pick = (k) => list.map((i) => i[k]).filter((v) => typeof v === "number");
    return {
      state,
      minutes: list.length,
      app_pct: stats(pick("app_pct")),
      web_pct: stats(pick("web_pct")),
      ipc_per_min: stats(pick("ipc_per_min")),
      read_mb_per_min: stats(pick("read_mb_per_min")),
      write_mb_per_min: stats(pick("write_mb_per_min")),
      other_mb_per_min: stats(pick("other_mb_per_min")),
    };
  });
  byState.sort((a, b) => b.minutes - a.minutes);
  return { memory, counts, byState };
}

/// The folders' sizes: the latest `disk` row, and the change since the
/// first row in the range that has the same figure. `data` holds the cache
/// and logs when they are the default folders, so from 2026-12-16 the app's
/// own files are `own` (data without them), shown in its place.
export function diskSummary(rows) {
  if (!rows.length) return null;
  const last = rows[rows.length - 1];
  const names = typeof last.own_mb === "number" ? ["cache", "own", "logs"] : ["cache", "data", "logs"];
  const parts = names.map((name) => {
    const key = `${name}_mb`;
    const first = rows.find((r) => typeof r[key] === "number");
    return {
      name,
      mb: last[key] ?? null,
      files: last[`${name}_files`] ?? null,
      since: first?.t ?? null,
      change_mb: typeof last[key] === "number" && first ? last[key] - first[key] : null,
    };
  });
  return { at: last.t, parts };
}

const DISK_LABELS = { cache: "cache", data: "data (cache and logs included)", own: "data (without cache and logs)", logs: "logs" };

// ---- Output ---------------------------------------------------------------

function pad(n, width = 2) {
  return String(n).padStart(width, "0");
}

export function localTime(t) {
  const d = new Date(t);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

function num(v, digits = 0) {
  return v === null || v === undefined ? "–" : Number(v).toFixed(digits);
}

function statLine(s, unit = "ms", digits = 0) {
  return s.n ? `p50 ${num(s.p50, digits)} ${unit}, p95 ${num(s.p95, digits)} ${unit}, max ${num(s.max, digits)} ${unit} (n=${s.n})` : "none";
}

/// One field row as a short timeline line.
function rowLine(r) {
  const at = localTime(r.t);
  switch (r.kind) {
    case "audio":
      return `${at}  audio ${r.event} ${r.track ?? ""}${r.gap_ms !== undefined ? ` gap ${r.gap_ms} ms` : ""}${r.count !== undefined ? ` x${r.count}` : ""}`;
    case "ttfs":
      return `${at}  ttfs ${r.ms} ms ${r.track ?? ""}`;
    case "sample":
      return `${at}  sample mem ${r.mem_mb ?? "?"} MB, ${r.ctx?.status ?? "?"}${r.ctx?.hidden ? " (hidden)" : ""}`;
    case "log":
      return `${at}  ${r.level} ${r.target}: ${r.message}`;
    case "invoke_error":
      return `${at}  command ${r.command} failed after ${r.ms} ms: ${r.message}`;
    case "invoke_slow":
      return `${at}  command ${r.command} took ${r.ms} ms`;
    case "long_frame":
      return `${at}  long frame ${r.ms} ms on ${r.route ?? "?"}${r.script ? ` (${r.script})` : ""}`;
    case "route":
      return `${at}  page ${r.route}`;
    case "second_launch":
      return `${at}  second launch (focused this copy)`;
    case "disk":
      return `${at}  disk cache ${r.cache_mb ?? "?"} MB, data ${r.own_mb ?? r.data_mb ?? "?"} MB`;
    case "js_error":
    case "rejection":
      return `${at}  ${r.kind}: ${r.message}${r.source ? ` @ ${r.source}` : ""}`;
    case "mark":
      return `${at}  startup ${r.name} at ${r.since_start_ms} ms`;
    default:
      return `${at}  ${r.kind}`;
  }
}

export function render(report) {
  const out = [];
  const line = (s = "") => out.push(s);
  if (!report.range) {
    line("No field rows in this range.");
    return out.join("\n");
  }
  line(`# Field log: ${localTime(report.range.from)} to ${localTime(report.range.to)}`);
  if (report.devLeftOut) line(`(${report.devLeftOut} dev-run session(s) left out; --dev includes them)`);
  line();
  line("## Sessions");
  for (const s of report.sessions) {
    line(`- ${localTime(s.start)}  v${s.version ?? "?"}${s.dev ? " (dev run)" : ""}  ${num(s.hours, 1)} h  ${s.ending}`);
  }
  line();
  line("## Startup (ms since the process started)");
  for (const m of report.startup) line(`- ${m.name}: ${statLine(m)}`);
  line();
  const p = report.playback;
  line("## Playback");
  line(`- Time to first sound: ${statLine(p.ttfs)}`);
  for (const s of p.slowStarts) {
    const stages = Object.entries(s.stages).map(([k, v]) => `${k} -${v}`).join(", ");
    line(`  - ${localTime(s.t)} ${s.ms} ms ${s.track ?? ""}${stages ? ` (${stages} ms)` : ""}`);
  }
  line(`- Gaps between tracks: ${statLine(p.gaps)}; ${p.audibleGaps.length} at or over ${AUDIBLE_GAP_MS} ms`);
  for (const g of p.audibleGaps.slice(0, 10)) line(`  - ${localTime(g.t)} ${g.gap_ms} ms before ${g.track ?? "?"}`);
  line(`- Underruns: ${p.underruns}${p.underrunTracks.length ? ` (${p.underrunTracks.map((u) => `${u.track} x${u.count}`).join(", ")})` : ""}`);
  line(`- Cache: ${p.cache.hits} hits, ${p.cache.misses} misses${p.cache.hitRate === null ? "" : ` (${num(p.cache.hitRate * 100)} % hits)`}`);
  line();
  line("## Resources");
  for (const m of report.resources.memory) {
    line(`- ${m.s}: peak ${m.peak_mb} MB (private ${m.private_peak_mb ?? "–"} MB), ${m.first_mb} → ${m.last_mb} MB over ${num(m.hours, 1)} h${m.mb_per_hour === null ? "" : `, ${num(m.mb_per_hour, 1)} MB/h`}`);
  }
  for (const c of report.resources.counts ?? []) {
    line(`- ${c.s}: ${c.what} ${c.first} → ${c.last} (max ${c.max}) over ${num(c.hours, 1)} h${c.per_hour === null ? "" : `, ${num(c.per_hour, 1)}/h`}`);
  }
  line("- CPU (% of one core) and desktop events per minute, by state:");
  for (const s of report.resources.byState) {
    line(`  - ${s.state} (${s.minutes} min): app ${statLine(s.app_pct, "%", 1)}; webview ${statLine(s.web_pct, "%", 1)}; events/min p50 ${num(s.ipc_per_min.p50)}`);
  }
  if (report.resources.byState.some((s) => s.read_mb_per_min.n)) {
    line("- App I/O in MB per minute, by state (p50 / max; read and write are mostly files, other is mostly the network):");
    for (const s of report.resources.byState) {
      if (!s.read_mb_per_min.n) continue;
      const io = (st) => `${num(st.p50, 2)} / ${num(st.max, 2)}`;
      line(`  - ${s.state}: read ${io(s.read_mb_per_min)}, write ${io(s.write_mb_per_min)}, other ${io(s.other_mb_per_min)}`);
    }
  }
  const disk = report.resources.disk;
  if (disk) {
    line(`- On disk at ${localTime(disk.at)}:`);
    for (const p of disk.parts) {
      if (p.mb === null) continue;
      line(`  - ${DISK_LABELS[p.name]}: ${p.mb} MB in ${p.files} files${p.change_mb ? ` (${p.change_mb > 0 ? "+" : ""}${p.change_mb} MB since ${localTime(p.since)})` : ""}`);
    }
  }
  line();
  line("## UI");
  line("- Long frames by page:");
  for (const f of report.ui.longFrames) line(`  - ${f.route}: ${statLine(f)}${f.topScript ? `; mostly ${f.topScript}` : ""}`);
  line("- Script errors:");
  for (const e of report.ui.scriptErrors) line(`  - x${e.count} ${e.key} (last ${localTime(e.last)}${e.example.source ? `, ${e.example.source}` : ""})`);
  line("- Failed commands:");
  for (const e of report.ui.failedCommands) line(`  - x${e.count} ${e.key} (last ${localTime(e.last)})`);
  line("- Slow commands:");
  for (const c of report.ui.slowCommands) line(`  - ${c.command}: ${statLine(c)}${c.routes.length ? ` on ${c.routes.join(", ")}` : ""}`);
  line();
  line("## Warnings and errors");
  for (const e of report.problems.slice(0, 30)) line(`- x${e.count} ${e.key} (last ${localTime(e.last)})`);
  if (report.droppedProblemRows) line(`- ${report.droppedProblemRows} more were counted but not written (rate limit)`);
  line();
  line(`## Marked problems (${report.markers.length})`);
  for (const m of report.markers) {
    line();
    line(`### ${localTime(m.t)}  #${m.id} from ${m.source}${m.route ? ` on ${m.route}` : ""}`);
    line(`Note: ${m.note ?? "(none)"}`);
    if (m.ctx) {
      const c = m.ctx;
      line(`State: ${c.status ?? "?"}${c.hidden ? ", hidden" : ""}, output ${c.output ?? "?"}${c.bit_perfect ? " (bit-perfect)" : ""}${c.track ? `, ${c.track} at ${num((c.position_ms ?? 0) / 1000, 1)} s` : ""}${c.underruns !== undefined ? `, ${c.underruns} underruns so far` : ""}${m.mem_mb ? `, ${m.mem_mb} MB` : ""}`);
    }
    line("Field rows:");
    for (const r of m.rows) line(`  ${r.t <= m.t ? "" : "+"}${rowLine(r)}`);
    line("Text log:");
    for (const l of m.text) line(`  ${localTime(l.t)}  ${l.level} ${l.text}`);
  }
  return out.join("\n");
}

// ---- Command line ---------------------------------------------------------

export function parseArgs(argv) {
  const options = { dir: null, days: 7, since: null, json: false, dev: false };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--dir") options.dir = argv[++i];
    else if (arg === "--days") options.days = Number(argv[++i]);
    else if (arg === "--since") options.since = argv[++i];
    else if (arg === "--json") options.json = true;
    else if (arg === "--dev") options.dev = true;
    else throw new Error(`unknown argument ${arg}`);
  }
  if (!Number.isFinite(options.days) || options.days <= 0) throw new Error("--days takes a positive number");
  return options;
}

export function cutoff(options, now = Date.now()) {
  if (options.since) {
    const t = Date.parse(`${options.since}T00:00:00`);
    if (Number.isNaN(t)) throw new Error(`--since ${options.since} is not a date`);
    return t;
  }
  return now - options.days * DAY;
}

function main() {
  let options;
  try {
    options = parseArgs(process.argv.slice(2));
  } catch (e) {
    console.error(`${e.message}\nusage: report.mjs [--dir <logs>] [--days n | --since YYYY-MM-DD] [--dev] [--json]`);
    process.exit(2);
  }
  const dir = options.dir ?? defaultLogsDir();
  if (!existsSync(join(dir, "field"))) {
    console.error(`no field log under ${dir} (is this a preview build's logs folder?)`);
    process.exit(2);
  }
  const from = cutoff(options);
  const read = readLogs(dir);
  const { text, bad } = read;
  // Whether a session was a dev run is in its session row, which can be
  // older than the range: decide on every row read, then cut the range.
  const kept = options.dev ? { rows: read.rows, left_out: 0 } : withoutDevRuns(read.rows, from);
  const report = summarize(
    kept.rows.filter((r) => r.t >= from),
    text.filter((l) => l.t >= from),
  );
  report.devLeftOut = kept.left_out;
  if (options.json) {
    console.log(JSON.stringify({ ...report, unreadableLines: bad }, null, 2));
  } else {
    console.log(render(report));
    if (bad) console.log(`\n(${bad} unreadable line(s) skipped)`);
  }
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) main();
