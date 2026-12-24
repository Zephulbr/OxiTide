// The pure parts of the Local scenarios (V2-D42; docs/agents/perf.md), apart so
// local.test.mjs can test them. local-run.mjs prepares a run, drive.mjs drives it.

/// The design's S11 to S15 became S19 to S23: S11 to S14 were already Track 13's.
/// `tracks`: the generated library's size. `fresh`: a data root of its own for every run,
/// with nothing in it; the others share one whose library is indexed. `tidal`: TIDAL is on
/// too, for the two that repeat a TIDAL scenario's start.
const SMALL = 1_000;
const FULL = 20_000;
export const LOCAL_SCENARIOS = Object.freeze({
  "S1-local": { tracks: FULL, tidal: true },
  "S2-local": { tracks: FULL, tidal: true },
  "S7-mixed": { tracks: FULL },
  "S19-1k": { tracks: SMALL, fresh: true },
  "S19-20k": { tracks: FULL, fresh: true },
  S20: { tracks: FULL },
  S21: { tracks: FULL },
  S22: { tracks: FULL },
  "S23-instrument": { tracks: FULL, mode: "instrument" },
  "S23-atmosphere": { tracks: FULL, mode: "atmosphere" },
  "S23-rack": { tracks: FULL, mode: "rack" },
});

/// Indexes the library once for the scenarios that share a data root; measures nothing.
export const PREPARE_SCENARIO = "local-prepare";

export function localPlan(id) {
  if (!Object.hasOwn(LOCAL_SCENARIOS, id)) return null;
  const { tracks, fresh = false, tidal = false, mode = null } = LOCAL_SCENARIOS[id];
  return { tracks, fresh, tidal, mode };
}

/// A run's settings: past onboarding, silent, nothing in the background, the window
/// maximised. No library folder: the app adds that itself (`perf_add_library`), since only
/// it can name the drive.
export function configText() {
  return `[audio]
volume = 0.0

[ui]
onboarded = true
window_maximized = true
close_to_tray = false

[updates]
check_on_start = false

[playback]
autoplay = false

[sources]
order = ["local", "tidal"]
disabled = ["tidal"]
default = "local"

[local]
analysis = false
`;
}

/// `config.toml` with TIDAL switched on or off, every other line as the app wrote it.
export function withTidal(text, on) {
  let section = "";
  let found = false;
  const lines = text.split("\n").map((line) => {
    const header = line.match(/^\s*\[([^[\]]+)\]\s*$/);
    if (header) section = header[1];
    if (section !== "sources" || !/^\s*disabled\s*=/.test(line)) return line;
    found = true;
    return `disabled = ${on ? "[]" : '["tidal"]'}`;
  });
  if (!found) throw new Error("config.toml has no [sources] disabled line");
  return lines.join("\n");
}

/// Three neighbours of one album, all FLAC (another format reopens the output): S22's
/// natural transitions. `rows` are
/// `library_tracks` rows.
export function albumRun(rows, count = 3) {
  const albums = new Map();
  for (const row of rows) {
    if (row.available === false || !row.album_ref || row.format?.codec !== "flac") continue;
    const list = albums.get(row.album_ref) ?? [];
    list.push(row);
    albums.set(row.album_ref, list);
  }
  return [...albums.values()].find((list) => list.length >= count)?.slice(0, count) ?? null;
}

/// What the app's `local_scan` rows say (`sources/scan_host.rs`). A scan that added files
/// is a first scan, one that changed nothing a rescan; of several of a kind the slowest
/// counts. One that was cancelled or failed is no measurement.
export function scanMetrics(rows) {
  const out = {};
  let started = null;
  for (const row of rows) {
    if (row.event === "started") {
      started = row.t_ms;
      continue;
    }
    if (row.event !== "finished" || started === null) continue;
    const ms = row.t_ms - started;
    started = null;
    if (!row.complete || !(row.seen > 0)) continue;
    const changed = row.added + row.updated + row.removed;
    const kind = row.added > 0 ? "scan" : changed === 0 ? "rescan" : null;
    if (kind === null || ms <= (out[`${kind}_ms`] ?? -1)) continue;
    out[`${kind}_ms`] = ms;
    out[`${kind}_files`] = row.seen - (row.failed ?? 0);
  }
  return out;
}
