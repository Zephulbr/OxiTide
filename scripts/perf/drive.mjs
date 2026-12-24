#!/usr/bin/env node
// Drives a scripted perf scenario through the WebView2 CDP endpoint.
// Requires Node 22+ (global WebSocket). Exits non-zero on failure.
import { setTimeout as delay } from "node:timers/promises";
import { commandChannel } from "./cdp.mjs";
import { albumRun, localPlan, PREPARE_SCENARIO } from "./local.mjs";
import { analysisOutcome, localQueueItem, longRows, requireLongTracks, s16Plan } from "./s16.mjs";
import { S18_ITEMS, S18_SPACING_MS, s18Item, s18Plan, s18StatusProblem, s18SyncMs } from "./s18.mjs";
import { cacheSettled, soakDone, soakPlan } from "./soak.mjs";

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(name);
  return i >= 0 ? args[i + 1] : fallback;
};
const scenario = flag("--scenario");
const port = Number(flag("--port", "9222"));
const timeoutMs = Number(flag("--timeout", "120000"));

if (!scenario) {
  console.error("usage: node drive.mjs --scenario <id> [--port 9222] [--timeout 120000]");
  process.exit(2);
}

async function connect() {
  const deadline = Date.now() + 30000;
  while (Date.now() < deadline) {
    try {
      const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
      const page = targets.find((t) => t.type === "page" && t.webSocketDebuggerUrl);
      if (page) return page.webSocketDebuggerUrl;
    } catch {
      /* not up yet */
    }
    await delay(500);
  }
  throw new Error(`no CDP page target on port ${port} within 30 s`);
}

const wsUrl = await connect();
const ws = new WebSocket(wsUrl);
const channel = commandChannel(ws);
const send = channel.send;
await new Promise((resolve, reject) => {
  ws.addEventListener("open", resolve, { once: true });
  ws.addEventListener("error", reject, { once: true });
});

async function evaluate(expression) {
  const result = await send("Runtime.evaluate", {
    expression,
    awaitPromise: true,
    returnByValue: true,
  });
  if (result.exceptionDetails) {
    const exception = result.exceptionDetails.exception;
    const detail = exception?.description ?? exception?.value ?? result.exceptionDetails.text;
    throw new Error(`evaluate failed: ${String(detail).split("\n")[0]}`);
  }
  return result.result.value;
}

const until = async (expression, label, maxMs = 30000) => {
  const deadline = Date.now() + maxMs;
  while (Date.now() < deadline) {
    if (await evaluate(expression)) return;
    await delay(500);
  }
  throw new Error(`timed out waiting for ${label}`);
};

const awaitLoggedIn = () =>
  until(
    '(async () => window.__TAURI_INTERNALS__ && (await window.__TAURI_INTERNALS__.invoke("auth_status")))()',
    "login",
    60000,
  );

const setUiMode = async (mode) => {
  const viaBridge = await evaluate('typeof window.__perf?.setMode === "function"');
  if (viaBridge) {
    await evaluate(`window.__perf.setMode(${JSON.stringify(mode)})`);
  } else {
    await evaluate(`window.__TAURI_INTERNALS__.invoke("set_ui_mode", { mode: ${JSON.stringify(mode)} })`);
  }
};

const setTheme = async (theme) => {
  const viaBridge = await evaluate('typeof window.__perf?.setTheme === "function"');
  if (viaBridge) {
    await evaluate(`window.__perf.setTheme(${JSON.stringify(theme)})`);
  } else {
    await evaluate(
      `window.__TAURI_INTERNALS__.invoke("set_theme", { theme: ${JSON.stringify(theme)} })`,
    );
  }
};

const invoke = (cmd, args) =>
  evaluate(
    args === undefined
      ? `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)})`
      : `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(args)})`,
  );

const tid = (id) => `tidal:${id}`;
const artRef = (value) => {
  if (!value) return null;
  if (/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(value)) {
    return `tidal:${value}`;
  }
  return /^https?:\/\//.test(value) ? `url:${value}` : null;
};

const trackToQueueItem = (t) => ({
  track_id: tid(t.id),
  title: t.title,
  artist: (t.artists ?? []).map((a) => a.name).join(", "),
  album: t.album?.title ?? "",
  duration_secs: t.duration,
  cover: artRef(t.album?.cover),
  artist_refs: (t.artists ?? []).map((a) => ({ ref: tid(a.id), name: a.name })),
  album_id: t.album ? tid(t.album.id) : null,
});

const getFavoriteTracks = () => invoke("get_favorite_tracks");

/// Fixed tracks for the scenarios whose numbers follow the music: S4's gaps
/// and S12's track changes follow the tracks' formats (a crossfade across a
/// format change drains and reopens), and S13's IPC bytes follow the level
/// frames. They used to take whatever the favourites were, so a new favourite
/// moved them (2026-11-11 S12/S13). These are the tracks the passing v1 final
/// corpus played (`corpus-20261111-043215`), in its order, so the budgets set
/// on it still apply. `--favorites` restores the old behaviour.
const PINNED_TRACKS = {
  // The three shortest favourites then (49 s, 50 s, 66 s).
  S4: [41352612, 458258760, 458258761],
  // Playback beside the Local analysis: tracks over 4 min, so the job gets real time
  // between its yields (T47; each played its full length, 254 s or more, in the
  // 2026-11 corpora's natural advances). The first two play out, the third starts.
  S16: [67231275, 146345183, 393610],
  // Four play inside the 10 min window; the fifth is the prefetch.
  S12: [31848667, 273827986, 31848669, 171907446, 3524513],
  S13: [31848667],
};

/// The scenario's pinned tracks, fetched by id, or the favourites when
/// `--favorites` is given.
const scenarioTracks = async (scenario) => {
  const ids = PINNED_TRACKS[scenario];
  if (!ids || process.argv.includes("--favorites")) return getFavoriteTracks();
  const tracks = [];
  for (const id of ids) {
    try {
      tracks.push(await invoke("get_track", { id }));
    } catch (e) {
      throw new Error(`${scenario}: pinned track ${id} is unavailable (${e}); re-pin it in drive.mjs or pass --favorites`);
    }
  }
  console.log(`${scenario}: pinned tracks ${ids.join(", ")}`);
  return tracks;
};

const playItems = (items, args = {}) => invoke("play_tracks", { items, start: 0, shuffle: false, ...args });

/// Playing means the position moves. `playing && position_ms > 0` alone also
/// held for a session stuck paused at a restored position, so silent runs
/// were measured as if they played.
const awaitPlaying = (label = "playback", maxMs = 30000) =>
  until(
    `(async () => {
      const get = () => window.__TAURI_INTERNALS__.invoke("get_playback_state");
      const a = await get();
      if (!a.playing) return false;
      await new Promise((r) => setTimeout(r, 700));
      const b = await get();
      return b.playing && b.current?.track_id === a.current?.track_id && b.position_ms > a.position_ms;
    })()`,
    label,
    maxMs,
  );

const awaitCurrentTrack = (trackId, label = `track ${trackId}`, maxMs = 30000) =>
  until(
    `(async () => { const s = await window.__TAURI_INTERNALS__.invoke("get_playback_state"); return !!s.current && s.current.track_id === ${JSON.stringify(trackId)}; })()`,
    label,
    maxMs,
  );

const requireTracks = (tracks, count) => {
  if (!Array.isArray(tracks) || tracks.length < count) {
    throw new Error(`need ${count} favorite track(s), got ${Array.isArray(tracks) ? tracks.length : 0}`);
  }
  return tracks;
};

/// The first `count` tracks over S16's minimum in the Local library, by title: the same
/// files in the job-on and the job-off run of one library.
const longLocalTracks = async (scenario, count) => {
  const found = [];
  const limit = 200;
  for (let offset = 0; found.length < count; offset += limit) {
    const page = await invoke("library_tracks", {
      source: "local",
      query: { sort: "title", direction: "ascending", page: { offset, limit } },
    });
    found.push(...longRows(page.items, count - found.length));
    if (offset + limit >= page.total) break;
  }
  if (found.length < count) {
    throw new Error(`${scenario}: the Local library needs ${count} tracks over 4 minutes, found ${found.length}`);
  }
  return found.map(localQueueItem);
};

/// S16, S16-local and S16-local-off (V2-D42, T47): two natural transitions while the
/// Local analysis works through a library, or (job off) with it idle.
const s16 = async (id) => {
  const plan = s16Plan(id);
  if (!plan.local) await awaitLoggedIn();
  await until("!!window.__TAURI_INTERNALS__", "app page");
  // A rebuilt local.db scans first, and the job waits for the scan: start once it has.
  await until(
    `(async () => {
      const invoke = window.__TAURI_INTERNALS__.invoke;
      const local = (await invoke("get_sources")).find((s) => s.key === "local");
      const status = await invoke("local_analysis_status");
      return local?.activity?.kind === "none" && status.total > 0 &&
        status.paused_reason !== "scan" && status.paused_reason !== "unavailable";
    })()`,
    `${id} a scanned Local library`,
    600_000,
  );
  const before = await invoke("local_analysis_status");
  console.log(`${id}: analysis before ${JSON.stringify(before)}`);
  if (plan.analysing && before.analysed + before.failed >= before.total) {
    throw new Error(`${id}: every Local track is already analysed; prepare the library again (docs/agents/perf.md, S16)`);
  }
  await invoke("set_repeat", { mode: "off" });
  const tracks = plan.local
    ? await longLocalTracks(id, 3)
    : requireTracks(await scenarioTracks("S16"), 3).map(trackToQueueItem);
  const items = requireLongTracks(id, tracks)
    .slice()
    .sort((a, b) => a.duration_secs - b.duration_secs)
    .slice(0, 3);
  const boundSecs = items[0].duration_secs + items[1].duration_secs + 90;
  console.log(
    `${id}: tracks=[${items.map((i) => `${i.track_id}:${i.duration_secs}s`).join(", ")}] two-transition bound=${boundSecs}s`,
  );
  await until("!!window.__perf", "__perf bridge");
  await measureStart();
  await playItems(items);
  await until(
    `(async () => { const s = await window.__TAURI_INTERNALS__.invoke("get_playback_state"); return s.playing && !!s.current && s.current.track_id === ${JSON.stringify(items[0].track_id)}; })()`,
    `${id} start track ${items[0].track_id}`,
    30000,
  );
  await awaitCurrentTrack(
    items[2].track_id,
    `${id} two natural transitions to track ${items[2].track_id}`,
    boundSecs * 1000,
  );
  await delay(1500);
  const after = await invoke("local_analysis_status");
  console.log(`${id}: analysis after ${JSON.stringify(after)}`);
  const analysed = analysisOutcome(id, before, after);
  await invoke("perf_submit_ui_metrics", { metrics: { s16: { analysed } } });
  if (plan.analysing) await invoke("perf_mark", { name: "s16_analysed" });
};

/// Waits until the Local library holds every generated track and no scan runs: every start
/// scans the folders again.
const localSettled = async (label, tracks, maxMs) => {
  const quiet = `(async () => {
    const invoke = window.__TAURI_INTERNALS__.invoke;
    const local = (await invoke("get_sources")).find((s) => s.key === "local");
    if (local?.activity?.kind !== "none") return false;
    const page = await invoke("library_tracks", {
      source: "local",
      query: { sort: "title", direction: "ascending", page: { offset: 0, limit: 1 } },
    }).catch(() => null);
    return page !== null && page.total === ${tracks};
  })()`;
  const deadline = Date.now() + maxMs;
  // Twice: at the start the scan may not have begun yet.
  for (let held = 0; held < 2; ) {
    held = (await evaluate(quiet)) ? held + 1 : 0;
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${label} (${tracks} tracks)`);
    await delay(held > 0 ? 1000 : 250);
  }
};

const localRows = async (offset, limit) =>
  (
    await invoke("library_tracks", {
      source: "local",
      query: { sort: "album", direction: "ascending", page: { offset, limit } },
    })
  ).items;

/// The Local scenarios (V2-D42): the generated library on a data root of its own
/// (`local-run.mjs`), signed in or not. S1-local and S2-local only start the app, like S1
/// and S2.
const localScenario = async (id, applyMode) => {
  const plan = localPlan(id) ?? { tracks: Number(flag("--tracks")), fresh: false };
  const library = flag("--library");
  const { tracks } = plan;
  await until("!!window.__TAURI_INTERNALS__ && !!window.__perf", "app page", 60_000);
  if (plan.fresh || id === PREPARE_SCENARIO) {
    if (!library) throw new Error(`${id}: --library is missing`);
    // The index opens on the startup thread; a folder is refused until it has.
    await until(
      `window.__TAURI_INTERNALS__.invoke("library_tracks", {
        source: "local",
        query: { sort: "title", direction: "ascending", page: { offset: 0, limit: 1 } },
      }).then(() => true, () => false)`,
      "the Local index",
    );
  }
  if (id === PREPARE_SCENARIO) {
    if ((await invoke("local_roots")).length === 0) await invoke("perf_add_library", { path: library });
    await localSettled("the library", tracks, 900_000);
    return;
  }
  if (plan.fresh) {
    // S19: a first scan, from adding the folder. The scan's own time is in the app's
    // `local_scan` rows; the first tracks are timed from here, as the library answers them.
    await delay(2000);
    await measureStart();
    const first = await evaluate(`(async () => {
      const invoke = window.__TAURI_INTERNALS__.invoke;
      const query = { sort: "title", direction: "ascending", page: { offset: 0, limit: 50 } };
      const started = performance.now();
      await invoke("perf_add_library", { path: ${JSON.stringify(library)} });
      while (performance.now() - started < 60_000) {
        const page = await invoke("library_tracks", { source: "local", query });
        if (page.items.length > 0) return performance.now() - started;
        await new Promise((resolve) => setTimeout(resolve, 25));
      }
      return null;
    })()`);
    if (first === null) throw new Error(`${id}: no track was listed within a minute`);
    console.log(`${id}: the first tracks after ${Math.round(first)} ms`);
    await invoke("perf_submit_ui_metrics", { metrics: { local: { first_tracks_ms: first } } });
    await localSettled(`${id}'s scan`, tracks, 900_000);
    // The UI sends its long tasks every 5 s.
    await delay(6000);
    return;
  }
  await localSettled(`${id}'s library`, tracks, 300_000);
  if (id === "S7-mixed") {
    for (let i = 0; i < 3; i++) {
      const loaded = await evaluate("window.__perf.measureQueueLoad(10000, true)");
      if (!loaded) throw new Error("S7-mixed: the Local library has too few tracks");
      await delay(1000);
    }
    await invoke("queue_clear");
    await delay(5000);
  } else if (id === "S20") {
    // The start's own scan was the first rescan; this is a second one, with warm folders.
    await invoke("local_rescan");
    await delay(1000);
    await localSettled("S20's rescan", tracks, 300_000);
  } else if (id === "S21") {
    // A file no earlier run has read, most likely: any of the library's.
    const [row] = await localRows(Math.floor(Math.random() * tracks), 1);
    const item = localQueueItem(row);
    console.log(`S21: ${item.track_id}`);
    await playItems([item]);
    await awaitPlaying("S21 playback", 10_000);
  } else if (id === "S22") {
    await invoke("set_repeat", { mode: "off" });
    const run = albumRun(await localRows(Math.floor(Math.random() * (tracks - 200)), 200));
    if (!run) throw new Error("S22: no album with three tracks");
    const items = run.map(localQueueItem);
    console.log(`S22: ${items.map((i) => `${i.track_id}:${i.duration_secs}s`).join(", ")}`);
    await playItems(items);
    await awaitCurrentTrack(items[2].track_id, "S22 two natural transitions", 60_000);
    await delay(1500);
  } else if (id.startsWith("S23")) {
    await applyMode();
    await evaluate('window.__perf.goto("local-tracks")');
    await until('!!document.querySelector("[data-perf-filter]")', "the Tracks filter");
    // The first filter loads the rest of the list; what is timed is typing in a full one.
    const loadMs = await evaluate(`(async () => {
      const started = performance.now();
      window.__perf.setFilter("a");
      while (!window.__perf.listReady()) {
        if (performance.now() - started > 60_000) return null;
        await new Promise((resolve) => setTimeout(resolve, 20));
      }
      return performance.now() - started;
    })()`);
    if (loadMs === null) throw new Error(`${id}: the ${tracks} rows were not loaded within a minute`);
    console.log(`${id}: ${tracks} rows loaded in ${Math.round(loadMs)} ms`);
    await invoke("perf_submit_ui_metrics", { metrics: { local: { list_load_ms: loadMs } } });
    await evaluate('window.__perf.setFilter("")');
    await delay(1000);
    for (const query of ["a", "th", "the ", "the e", ""]) {
      if (!(await evaluate(`window.__perf.measureFilter(${JSON.stringify(query)})`))) {
        throw new Error(`${id}: filter measurement unavailable`);
      }
      await delay(300);
    }
    for (const key of ["title", "duration", "title"]) {
      if (!(await evaluate(`window.__perf.measureSort(${JSON.stringify(key)})`))) {
        throw new Error(`${id}: sort measurement unavailable`);
      }
      await delay(500);
    }
    const albums = [...new Set((await localRows(0, 200)).map((row) => row.album_ref).filter(Boolean))].slice(0, 5);
    for (const album of albums) {
      if (!(await evaluate(`window.__perf.openLocalAlbum(${JSON.stringify(album)})`))) {
        throw new Error(`${id}: album ${album} did not open`);
      }
      await delay(500);
    }
    await evaluate('window.__perf.goto("local-tracks")');
    await until('!!document.querySelector("[data-perf-scroll]")', "track table");
    await delay(3000);
    // Frames and long tasks are those of the scrolling, as in S5.
    await measureStart();
    for (let i = 0; i < 12; i++) {
      await evaluate("window.__perf.scrollTracks(1200)");
      await delay(600);
    }
    await delay(6000);
  }
};

/// S18's fake, as `perf_cast_status` reports it; a failed call (an exe older than the
/// command) reads as no fake.
const castFake = () => invoke("perf_cast_status").catch(() => null);

/// Polls the fake until `check` holds.
const untilFake = async (check, label, maxMs) => {
  const deadline = Date.now() + maxMs;
  while (Date.now() < deadline) {
    const status = await castFake();
    if (status && check(status)) return status;
    await delay(100);
  }
  throw new Error(`timed out waiting for ${label}`);
};

/// S18 (M6b T65a): a cast of 1,000 synthetic items to the fake device of a `perf-cast`
/// build, then 50 edits through the UI's own commands; measured from `measure_start`
/// (the fake holds all 1,000) to the end. `cast_sync_ms` is the time from the last edit
/// to the fake cloud queue matching the engine's queue again.
const s18 = async () => {
  const fake = await castFake();
  const off = s18StatusProblem(fake);
  if (off) throw new Error(`S18: ${off}`);
  console.log(`S18: fake device "${fake.device_name}" on loopback`);
  await invoke("set_repeat", { mode: "off" });
  if (!(await evaluate(`window.__perf.measureQueueLoad(${S18_ITEMS})`))) {
    throw new Error("S18: the synthetic queue did not load");
  }
  const started = Date.now();
  await invoke("cast_to", { deviceId: fake.device_id });
  await until(
    '(async () => (await window.__TAURI_INTERNALS__.invoke("get_cast_status")).phase === "casting")()',
    "S18 casting",
    30_000,
  );
  const loaded = await untilFake(
    (s) => s.in_sync && s.queue_len === S18_ITEMS,
    `S18 ${S18_ITEMS} items in the fake cloud queue`,
    60_000,
  );
  console.log(`S18: casting, ${loaded.queue_len} items in the cloud after ${Date.now() - started} ms (${loaded.requests} requests)`);
  await delay(2000);
  const before = await castFake();
  await measureStart();
  const plan = s18Plan();
  let lastEditAt = null;
  for (const [i, edit] of plan.entries()) {
    if (edit.kind === "remove") {
      await invoke("queue_remove", { index: edit.index });
    } else if (edit.kind === "play_next") {
      await invoke("queue_play_next", { items: [s18Item(edit.id)] });
    } else if (edit.kind === "add") {
      await invoke("queue_add", { items: [s18Item(edit.id)] });
    } else if (edit.kind === "move") {
      await invoke("queue_reorder", { from: edit.from, to: edit.to });
    } else {
      // The queue rail's click: the whole queue, kept in order, from that item.
      const state = await invoke("get_playback_state");
      if (state.queue.length !== plan[i - 1].length) {
        throw new Error(`S18: the queue holds ${state.queue.length} items, the plan ${plan[i - 1].length}`);
      }
      await invoke("play_tracks", { items: state.queue, start: edit.start, shuffle: false, keepOrder: true });
    }
    lastEditAt = Date.now();
    if (i < plan.length - 1) await delay(S18_SPACING_MS);
  }
  // In sync, and still so with no new write 1.5 s later (the mirror coalesces).
  let synced = null;
  const syncDeadline = Date.now() + 30_000;
  while (!synced) {
    const seen = await untilFake((s) => s.in_sync, "S18 the fake cloud queue in sync", Math.max(0, syncDeadline - Date.now()));
    await delay(1500);
    const again = await castFake();
    if (again?.in_sync && again.last_write_unix_ms === seen.last_write_unix_ms) synced = again;
  }
  const problem = s18StatusProblem(synced);
  if (problem) throw new Error(`S18: ${problem}`);
  const last = plan[plan.length - 1];
  if (synced.engine_len !== last.length) {
    throw new Error(`S18: the engine holds ${synced.engine_len} items, the plan ${last.length}`);
  }
  const castSyncMs = s18SyncMs(lastEditAt, synced.last_write_unix_ms);
  const s18Metrics = {
    cast_sync_ms: castSyncMs,
    requests: synced.requests,
    edit_requests: synced.requests - before.requests,
    device_commands: synced.device_commands,
    stale: synced.stale,
    edits: plan.length,
    items: synced.queue_len,
  };
  console.log(`S18: ${JSON.stringify(s18Metrics)}`);
  await invoke("perf_submit_ui_metrics", { metrics: { s18: s18Metrics } });
  await invoke("stop_cast", { keepPlaying: false });
  await until(
    '(async () => (await window.__TAURI_INTERNALS__.invoke("get_cast_status")).phase === "idle")()',
    "S18 cast stopped",
    15_000,
  );
  await untilFake((s) => s.deletes >= 1, "S18 the cloud queue deleted", 15_000);
  await invoke("queue_clear");
  await delay(3000);
};

/// Waits until a play that missed the cache has committed its entry. The old
/// "nothing pending and none seen" shortcut also held before the download
/// had started, so the replay missed too (S3-hit's 0-hit runs after S3-miss
/// cleared the cache). A play that hit needs no wait.
const awaitWarmCache = async (beforeBytes, label = "cache write", maxMs = 300000) => {
  const perf = await invoke("get_perf_snapshot");
  if (perf.cache_hits > 0) return;
  const deadline = Date.now() + maxMs;
  while (Date.now() < deadline) {
    const status = await invoke("get_cache_status");
    if (status.pending_bytes === 0 && status.used_bytes > beforeBytes) return;
    await delay(500);
  }
  throw new Error(`timed out waiting for ${label}`);
};

/// Waits until the track playing is in the cache, or was there before. Unlike `awaitWarmCache`
/// this also holds on a full cache, where storing one track evicts another.
const awaitStored = async (beforeBytes, label, maxMs = 180_000) => {
  if ((await invoke("get_perf_snapshot")).cache_hits > 0) return;
  const deadline = Date.now() + maxMs;
  let quietSince = null;
  while (Date.now() < deadline) {
    const status = await invoke("get_cache_status");
    quietSince = status.pending_bytes > 0 ? null : (quietSince ?? Date.now());
    if (cacheSettled(status, beforeBytes, quietSince === null ? 0 : Date.now() - quietSince)) return;
    await delay(500);
  }
  throw new Error(`timed out waiting for ${label}`);
};

/// Chromium's cumulative page counters plus the animations running right now,
/// written as a `ui_metrics` row with a `page` field. The checker turns two
/// rows into per-minute rates, so work an idle window still does (style,
/// layout, script) shows up even with the frame sampler off.
const PAGE_COUNTERS = {
  LayoutCount: "layouts",
  RecalcStyleCount: "style_recalcs",
  LayoutDuration: "layout_s",
  RecalcStyleDuration: "style_s",
  ScriptDuration: "script_s",
  TaskDuration: "task_s",
  JSHeapUsedSize: "js_heap_bytes",
  Nodes: "nodes",
};
const snapPage = async (label) => {
  try {
    const { metrics } = await send("Performance.getMetrics");
    const page = { label };
    for (const { name, value } of metrics) {
      if (PAGE_COUNTERS[name]) page[PAGE_COUNTERS[name]] = value;
    }
    // Compositor-only animations never touch the counters above.
    page.animations = await evaluate(
      `document.getAnimations().filter((a) => a.playState === "running").map((a) => {
        const el = a.effect?.target;
        const what = el ? el.tagName.toLowerCase() + (el.classList.length ? "." + [...el.classList].join(".") : "") : "?";
        return (a.animationName ?? a.transitionProperty ?? a.constructor.name) + " " + what;
      }).slice(0, 20)`,
    );
    await invoke("perf_submit_ui_metrics", { metrics: { page } });
  } catch (e) {
    console.error(`page counters (${label}) unavailable: ${e.message}`);
  }
};

/// Starts the steady window: the mark the checker measures from, and the
/// first page-counter row. The UI's frame and long-task samples restart here,
/// so start-up, a mode switch or a fixture load before it cannot land in the
/// window's frame and long-task rows (the checker drops rows before the mark).
const measureStart = async () => {
  await invoke("perf_mark", { name: "measure_start" });
  await evaluate("window.__perf?.resetSamples?.()");
  await snapPage("measure_start");
};

/// `--minutes` for the timed idle scenarios, else the scenario's default.
const minutesFlag = (fallback) => {
  const raw = Number(flag("--minutes", String(fallback)));
  return Number.isFinite(raw) && raw > 0 ? raw : fallback;
};

const scenarioFallback = async (id) => {
  // S8/S9 (memory over long playback) are pinned to Atmosphere dark, the
  // default and everyday look and the heaviest one (backdrop, dynamic colour,
  // the now-playing mark): otherwise their ceilings move with the owner's
  // last look (2026-11-04: Studio in the morning, Atmosphere at night).
  const memorySoak = id.startsWith("S8") || id.startsWith("S9");
  const targetMode = id.startsWith("S5-atmosphere") || id === "S14" || id === "S18" || memorySoak
    ? "atmosphere"
    : id.startsWith("S5") || id.startsWith("S6")
      ? "instrument"
      : id === "S13"
        ? "rack"
        : (localPlan(id)?.mode ?? null);
  let originalMode = null;
  let modeApplied = false;
  /// Runs after login and `__perf` are up. The config read must happen here,
  /// not at connect time: WebView2 starts on about:blank and the eager read
  /// raced the navigation, silently skipping the pin (and the restore).
  const applyScenarioMode = async () => {
    if (!targetMode || modeApplied) return;
    try {
      originalMode = await evaluate(
        'window.__TAURI_INTERNALS__.invoke("get_config").then((c) => c.ui.mode)',
      );
    } catch {
      originalMode = null; // cannot restore -> leave the owner's setting untouched
    }
    if (!originalMode || originalMode === targetMode) return;
    modeApplied = true;
    try {
      await setUiMode(targetMode);
    } catch (e) {
      console.error(`mode switch to ${targetMode} failed: ${e.message}`);
    }
  };
  const targetTheme = id.endsWith("-light") ? "light" : memorySoak ? "dark" : null;
  let originalTheme = null;
  let themeApplied = false;
  const applyScenarioTheme = async () => {
    if (!targetTheme || themeApplied) return;
    try {
      originalTheme = await evaluate(
        'window.__TAURI_INTERNALS__.invoke("get_config").then((c) => c.ui.theme)',
      );
    } catch {
      originalTheme = null;
    }
    if (!originalTheme || originalTheme === targetTheme) return;
    themeApplied = true;
    try {
      await setTheme(targetTheme);
    } catch (e) {
      console.error(`theme switch to ${targetTheme} failed: ${e.message}`);
    }
  };
  /// S8/S9: pin the look before playback starts, and wait until it shows.
  const applySoakLook = async () => {
    await until("!!window.__perf", "__perf bridge");
    await applyScenarioMode();
    await applyScenarioTheme();
    await until(
      `document.documentElement.dataset.mode === ${JSON.stringify(targetMode)} && document.documentElement.dataset.theme === ${JSON.stringify(targetTheme)}`,
      `${targetMode} ${targetTheme} look pin`,
    );
    const look = await evaluate(
      "({ mode: document.documentElement.dataset.mode ?? null, w: innerWidth, h: innerHeight, dpr: devicePixelRatio })",
    );
    console.log(`${id}: look ${JSON.stringify(look)}`);
  };
  try {
    // Whole-run window for scenarios without a `measure_start`.
    await until("!!window.__TAURI_INTERNALS__", "app page").then(
      () => snapPage("start"),
      () => {},
    );
    if (id === PREPARE_SCENARIO || (localPlan(id) && !localPlan(id).tidal)) {
      await localScenario(id, applyScenarioMode);
    } else if (id.startsWith("S5")) {
      await awaitLoggedIn();
      await until("!!window.__perf", "__perf bridge");
      await applyScenarioMode();
      await applyScenarioTheme();
      if (targetTheme) {
        await until(
          `document.documentElement.dataset.theme === ${JSON.stringify(targetTheme)}`,
          `${targetTheme} theme pin`,
        );
      }
      await evaluate('window.__perf.goto("tracks")');
      await until('!!document.querySelector("[data-perf-scroll]")', "track table");
      await delay(3000);
      for (let i = 0; i < 12; i++) {
        await evaluate("window.__perf.scrollTracks(1200)");
        await delay(600);
      }
      await delay(3000);
    } else if (id.startsWith("S6")) {
      await awaitLoggedIn();
      await until("!!window.__perf", "__perf bridge");
      await applyScenarioMode();
      await evaluate('window.__perf.goto("tracks")');
      await until('!!document.querySelector("[data-perf-filter]")', "filter input");
      await until(
        'typeof window.__perf.loadSyntheticTracks === "function"',
        "synthetic fixture hook",
      );
      const loaded = await evaluate("window.__perf.loadSyntheticTracks(10000)");
      if (!loaded) throw new Error("S6: synthetic track fixture unavailable");
      await delay(2000); // let the 10k-row view render
      for (const query of ["a", "th", "the ", "the e", ""]) {
        const measured = await evaluate(`window.__perf.measureFilter(${JSON.stringify(query)})`);
        if (!measured) throw new Error("S6: filter measurement unavailable");
        await delay(300);
      }
      for (const key of ["title", "duration", "title"]) {
        const measured = await evaluate(`window.__perf.measureSort(${JSON.stringify(key)})`);
        if (!measured) throw new Error("S6: sort measurement unavailable");
        await delay(500);
      }
      await evaluate("window.__perf.gotoAlbum(0)");
      await until("window.__perf.albumHookReady()", "album hook");
      const albumMeasured = await evaluate("window.__perf.measureAlbumOpen(500)");
      if (!albumMeasured) throw new Error("S6: album measurement unavailable");
      await delay(2000);
      await delay(3000);
    } else if (id === "S7") {
      await awaitLoggedIn();
      const started = Date.now();
      const items = (await getFavoriteTracks()).map(trackToQueueItem);
      await playItems(items);
      console.log(`S7 invoked play_tracks for ${items.length} tracks`);
      console.log(`S7 command round-trip: ${Date.now() - started} ms`);
      await until("!!window.__perf", "__perf bridge");
      // End to end: command + engine state broadcast + IPC + UI reducer.
      for (let i = 0; i < 3; i++) {
        const loaded = await evaluate("window.__perf.measureQueueLoad(10000)");
        if (!loaded) throw new Error("S7: queue load measurement unavailable");
        await delay(1000);
      }
      await invoke("queue_clear");
      await delay(5000);
    } else if (id === "S11") {
      // Idle while paused: a track loaded and paused, nothing else happening.
      await awaitLoggedIn();
      const first = requireTracks(await getFavoriteTracks(), 1)[0];
      await playItems([trackToQueueItem(first)]);
      await awaitPlaying("S11 playback");
      await delay(3000);
      await invoke("play_pause");
      await until("!!window.__perf", "__perf bridge");
      await evaluate("window.__perf.sampleFrames(false)");
      await delay(10000);
      await measureStart();
      await delay(minutesFlag(5) * 60_000);
    } else if (id === "S12") {
      // Playing while hidden to the tray (close_to_tray on). The driver sends
      // the window the close request its close button sends (`perf_close_window`),
      // so the app's own close-to-tray path hides it; measurement starts 20 s
      // after the page reports itself hidden.
      await awaitLoggedIn();
      const config = await invoke("get_config");
      if (!config.ui.close_to_tray) throw new Error("S12 needs close to tray on (Settings)");
      const items = requireTracks(await scenarioTracks("S12"), 5).slice(0, 10).map(trackToQueueItem);
      await invoke("set_repeat", { mode: "all" });
      await playItems(items);
      await awaitPlaying("S12 playback");
      await until("!!window.__perf", "__perf bridge");
      await evaluate("window.__perf.sampleFrames(false)");
      await invoke("perf_close_window");
      await until('document.visibilityState === "hidden"', "S12 window hidden to the tray", 15_000);
      console.log("S12: window hidden to the tray");
      await delay(20_000);
      await measureStart();
      await delay(minutesFlag(10) * 60_000);
      await invoke("set_repeat", { mode: "off" });
    } else if (id === "S13") {
      // Rack with its meters running while playing; S5-style scroll first.
      await awaitLoggedIn();
      await until("!!window.__perf", "__perf bridge");
      await applyScenarioMode();
      const first = requireTracks(await scenarioTracks("S13"), 1)[0];
      // Repeat, so a short track cannot end inside the window.
      await invoke("set_repeat", { mode: "all" });
      const stored = (await invoke("get_cache_status")).used_bytes;
      await playItems([trackToQueueItem(first)]);
      await awaitPlaying("S13 playback");
      // Storing the track is not Rack's work: every run that had to fetch it read 2.0 % app
      // CPU, every one that found it 1.6 to 1.7 (2026-11-11, 2026-12-24).
      await awaitStored(stored, "S13 track stored");
      await evaluate('window.__perf.goto("tracks")');
      await until('!!document.querySelector("[data-perf-scroll]")', "track table");
      await delay(3000);
      await measureStart();
      for (let i = 0; i < 12; i++) {
        await evaluate("window.__perf.scrollTracks(1200)");
        await delay(600);
      }
      await delay(minutesFlag(2) * 60_000);
      // A run that went quiet measured idle meters, not Rack playing.
      await awaitPlaying("S13 still playing at the end", 3000);
      await invoke("set_repeat", { mode: "off" });
    } else if (id === "S14") {
      // Volume drag with a 10k queue loaded (paused, nothing fetched).
      await awaitLoggedIn();
      await until("!!window.__perf", "__perf bridge");
      await applyScenarioMode();
      const loaded = await evaluate("window.__perf.measureQueueLoad(10000)");
      if (!loaded) throw new Error("S14: queue load unavailable");
      await until('!!document.querySelector("[data-perf-volume]")', "volume slider");
      await delay(3000);
      await measureStart();
      const windowStart = Date.now();
      for (let i = 0; i < 3; i++) {
        const swept = await evaluate("window.__perf.sweepVolume(120)");
        if (!swept) throw new Error("S14: volume slider unavailable");
        await delay(1000);
      }
      // A fixed 15 s window: the sweeps step once per display frame, so they
      // take ~2.5 s at 144 Hz and ~6 s at 60 Hz, and a window that ended a
      // fixed time after them turned a faster display into higher per-minute
      // CPU and IPC rates for the same 360 volume changes. 15 s also covers
      // the CPU/IPC samples (2 s apart) after the last sweep.
      await delay(Math.max(6000, 15_000 - (Date.now() - windowStart)));
      await invoke("queue_clear");
    } else if (id === "S18") {
      // A cast to S18's fake device (`perf-cast` builds); Atmosphere, as S14.
      await awaitLoggedIn();
      await until("!!window.__perf", "__perf bridge");
      await applyScenarioMode();
      await s18();
    } else if (id.startsWith("S3-miss")) {
      await awaitLoggedIn();
      await invoke("clear_cache");
      const first = requireTracks(await getFavoriteTracks(), 1)[0];
      await playItems([trackToQueueItem(first)]);
      await awaitPlaying("S3-miss playback");
      await delay(2000);
    } else if (id.startsWith("S3-hit")) {
      await awaitLoggedIn();
      const beforeBytes = (await invoke("get_cache_status")).used_bytes;
      const first = requireTracks(await getFavoriteTracks(), 1)[0];
      const item = trackToQueueItem(first);
      await playItems([item]);
      await awaitPlaying("S3-hit first play");
      await delay(1000);
      await awaitWarmCache(beforeBytes, "S3-hit cache write");
      await playItems([item]);
      await awaitPlaying("S3-hit replay");
      await delay(2000);
    } else if (id.startsWith("S4")) {
      await awaitLoggedIn();
      await invoke("set_repeat", { mode: "off" });
      const items = requireTracks(await scenarioTracks("S4"), 3)
        .slice()
        .sort((a, b) => (a.duration ?? 0) - (b.duration ?? 0))
        .slice(0, 3)
        .map(trackToQueueItem);
      const boundSecs = items[0].duration_secs + items[1].duration_secs + 90;
      console.log(
        `S4: tracks=[${items.map((i) => `${i.track_id}:${i.duration_secs}s`).join(", ")}] two-transition bound=${boundSecs}s`,
      );
      await playItems(items);
      await until(
        `(async () => { const s = await window.__TAURI_INTERNALS__.invoke("get_playback_state"); return s.playing && !!s.current && s.current.track_id === ${JSON.stringify(items[0].track_id)}; })()`,
        `S4 start track ${items[0].track_id}`,
        30000,
      );
      await awaitCurrentTrack(
        items[2].track_id,
        `S4 two natural transitions to track ${items[2].track_id}`,
        boundSecs * 1000,
      );
      await delay(1500);
    } else if (s16Plan(id)) {
      await s16(id);
    } else if (id.startsWith("S8")) {
      await awaitLoggedIn();
      await applySoakLook();
      const originalQuality = await evaluate(
        'window.__TAURI_INTERNALS__.invoke("get_config").then((c) => c.streaming.quality)',
      ).catch(() => null);
      try {
        await invoke("set_preferred_quality", { quality: "max" });
        await invoke("set_repeat", { mode: "all" });
        const items = requireTracks(await getFavoriteTracks(), 10)
          .slice()
          .sort((a, b) => (a.duration ?? 0) - (b.duration ?? 0))
          .slice(0, 10)
          .map(trackToQueueItem);
        // From an empty cache, so the first pass stores all ten and the second one's
        // hits are of what it stored. Each track plays only until it is in the cache
        // (first pass) or has started from it (second): the same ten misses and ten
        // hits as playing them out twice, in minutes.
        await invoke("clear_cache");
        await playItems(items);
        for (const pass of [1, 2]) {
          for (const [i, item] of items.entries()) {
            const before = (await invoke("get_cache_status")).used_bytes;
            await awaitCurrentTrack(item.track_id, `S8 pass ${pass}, track ${i + 1}`);
            await awaitPlaying(`S8 pass ${pass}, track ${i + 1} playing`);
            const deadline = Date.now() + 180_000;
            let quietSince = null;
            while (pass === 1) {
              const status = await invoke("get_cache_status");
              quietSince = status.pending_bytes > 0 ? null : (quietSince ?? Date.now());
              if (cacheSettled(status, before, quietSince === null ? 0 : Date.now() - quietSince)) break;
              if (Date.now() > deadline) throw new Error(`S8: track ${item.track_id} was still being stored after 3 min`);
              await delay(500);
            }
            await delay(2000);
            if (pass === 1 || i < items.length - 1) await invoke("next");
          }
          const status = await invoke("get_cache_status");
          console.log(`S8: pass ${pass} done, ${Math.round(status.used_bytes / 1_048_576)} MB in the cache`);
        }
      } finally {
        try {
          if (originalQuality) await invoke("set_preferred_quality", { quality: originalQuality });
          await invoke("set_repeat", { mode: "off" });
        } catch (e) {
          console.error(`S8 settings restore failed: ${e.message}`);
        }
      }
    } else if (id.startsWith("S9")) {
      const plan = soakPlan(id, { minutes: Number(flag("--minutes")), paceSeconds: Number(flag("--pace")) });
      console.log(`${id}: a track change every ${plan.paceMs / 1000} s, ${plan.changes ? `${plan.changes} changes` : `${plan.endMs / 60_000} min`}`);
      await awaitLoggedIn();
      await applySoakLook();
      const originalQuality = await evaluate(
        'window.__TAURI_INTERNALS__.invoke("get_config").then((c) => c.streaming.quality)',
      ).catch(() => null);
      const items = requireTracks(await getFavoriteTracks(), 20).slice(0, 20).map(trackToQueueItem);
      try {
        await invoke("set_repeat", { mode: "all" });
        await playItems(items);
        const startedAt = Date.now();
        let iteration = 0;
        let highQuality = false;
        let lastLoggedMin = 0;
        while (!soakDone(plan, iteration, Date.now() - startedAt)) {
          const changeAt = Date.now();
          iteration += 1;
          await invoke("next");
          if (iteration % 4 === 0) {
            highQuality = !highQuality;
            await invoke("set_preferred_quality", { quality: highQuality ? "max" : "lossless" });
          }
          if (iteration % 10 === 0) {
            await invoke("play_pause");
            await delay(1000);
            await invoke("play_pause");
          }
          const elapsedMin = Math.floor((Date.now() - startedAt) / 60000);
          if (elapsedMin >= lastLoggedMin + 5) {
            lastLoggedMin = elapsedMin;
            console.log(`${id}: ${elapsedMin} min elapsed, ${iteration} changes`);
          }
          const left = plan.endMs === null ? Infinity : startedAt + plan.endMs - Date.now();
          await delay(Math.max(0, Math.min(changeAt + plan.paceMs - Date.now(), left)));
        }
        console.log(`${id}: done after ${Math.round((Date.now() - startedAt) / 60_000)} min, ${iteration} changes`);
      } finally {
        try {
          if (originalQuality) await invoke("set_preferred_quality", { quality: originalQuality });
          await invoke("set_repeat", { mode: "off" });
        } catch (e) {
          console.error(`${id} settings restore failed: ${e.message}`);
        }
      }
    } else {
      // Start-only scenarios (S1/S2 and manual ones): idle while marks accumulate.
      await delay(Number(flag("--idle", "8000")));
    }
    await snapPage("end");
  } finally {
    if (modeApplied) {
      try {
        await setUiMode(originalMode);
      } catch (e) {
        console.error(`mode restore to ${originalMode} failed: ${e.message}`);
      }
    }
    if (themeApplied) {
      try {
        await setTheme(originalTheme);
      } catch (e) {
        console.error(`theme restore to ${originalTheme} failed: ${e.message}`);
      }
    }
  }
};

try {
  await send("Runtime.enable");
} catch {
  /* older targets may not need it */
}
try {
  await send("Performance.enable");
} catch {
  /* page counters stay unmeasured */
}

await scenarioFallback(scenario).catch((e) => {
  console.error(`driver failed: ${e.message}`);
  process.exitCode = 1;
});
// End through the normal exit path (session flush, history finalize); the
// runner force-kills only if the app is still up afterwards.
if (!args.includes("--no-quit")) {
  // The page goes away mid-call: the open command then fails, which ends the wait.
  // The 3 s are for an app that stays up; unreferenced, they cost nothing otherwise.
  await Promise.race([invoke("perf_quit").catch(() => {}), delay(3000, undefined, { ref: false })]);
}
channel.close();
