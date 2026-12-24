#!/usr/bin/env node
// Prepares a Local perf scenario (V2-D42; docs/agents/perf.md) for run-scenario.ps1:
//   node local-run.mjs known    --scenario S20            prints yes or no
//   node local-run.mjs library  --scenario S20            makes its library if it is missing
//   node local-run.mjs before   --scenario S20 --exe <exe> --identity preview
//        before every run; prints { dataRoot, webview, library, tracks, prepare } as JSON.
//        `prepare`: run the scenario "local-prepare" on that data root first.
//   node local-run.mjs prepared --scenario S20 --exe <exe> --identity preview
//        after a prepare run that worked
// Everything lives in .superpowers/perf/local (--base moves it): the generated libraries,
// the data roots the app uses instead of the user's, and one WebView2 profile.
import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { getIdentity } from "../lib/identity.mjs";
import { ensureLibrary, LIBRARY_VERSION } from "./library.mjs";
import { configText, localPlan, withTidal } from "./local.mjs";

/// Marks a folder as a data root of the harness. Nothing without it is ever removed.
const MARKER = "oxitide-perf-root.json";

const args = process.argv.slice(3);
const flag = (name, fallback = null) => {
  const i = args.indexOf(name);
  return i >= 0 && args[i + 1] !== undefined ? args[i + 1] : fallback;
};

/// The folder `config.toml` is in (`import::config_dir`).
const configDir = (root) => (process.platform === "win32" ? join(root, "config") : root);

const paths = (base, id, plan, identity) => ({
  library: join(base, `library-${plan.tracks}`),
  dataRoot: join(base, `${plan.fresh ? "fresh" : "indexed"}-${identity}`),
  webview: join(base, "webview"),
});

/// What an indexed root was prepared with: the library and the exe. Another of either
/// runs the preparation again, which costs an app start when the index still fits.
function stampFor(plan, exe) {
  const { mtimeMs, size } = statSync(exe);
  return JSON.stringify({ library: LIBRARY_VERSION, tracks: plan.tracks, exe: [resolve(exe), size, Math.round(mtimeMs)] });
}

function makeRoot(root) {
  mkdirSync(configDir(root), { recursive: true });
  writeFileSync(join(root, MARKER), "{}\n");
  writeFileSync(join(configDir(root), "config.toml"), configText());
}

function removeRoot(root) {
  if (!existsSync(root)) return;
  if (!existsSync(join(root, MARKER))) throw new Error(`${root} is not a perf data root; move it away first`);
  rmSync(root, { recursive: true, maxRetries: 10, retryDelay: 300 });
}

/// TIDAL's part of a run: on or off in the config, and the account's id and country beside
/// it, which a signed-in start reads. The sign-in itself is in the OS keyring as always.
function setTidal(root, on, identity) {
  const config = join(configDir(root), "config.toml");
  writeFileSync(config, withTidal(readFileSync(config, "utf8"), on));
  if (!on || process.platform !== "win32") return;
  const session = join(getIdentity(identity).configDir, "tidal_session.json");
  if (existsSync(session)) copyFileSync(session, join(configDir(root), "tidal_session.json"));
}

async function main() {
  const command = process.argv[2];
  const id = flag("--scenario");
  const plan = id && localPlan(id);
  if (command === "known") {
    console.log(plan ? "yes" : "no");
    return;
  }
  if (!plan) throw new Error(`${id} is not a Local scenario`);
  const here = dirname(fileURLToPath(import.meta.url));
  const base = resolve(flag("--base", join(here, "../../.superpowers/perf/local")));
  const identity = flag("--identity", "preview");
  const { library, dataRoot, webview } = paths(base, id, plan, identity);
  if (command === "library") {
    await ensureLibrary(library, plan.tracks);
    return;
  }
  const exe = flag("--exe");
  if (!exe) throw new Error("--exe is missing");
  const stamp = stampFor(plan, exe);
  if (command === "prepared") {
    writeFileSync(join(dataRoot, MARKER), `${stamp}\n`);
    return;
  }
  if (command !== "before") throw new Error(`unknown command: ${command}`);
  const { made } = await ensureLibrary(library, plan.tracks);
  if (plan.fresh || made) removeRoot(dataRoot);
  if (!existsSync(join(dataRoot, MARKER))) {
    if (existsSync(dataRoot)) throw new Error(`${dataRoot} is not a perf data root; move it away first`);
    makeRoot(dataRoot);
  }
  const prepare = !plan.fresh && readFileSync(join(dataRoot, MARKER), "utf8").trim() !== stamp;
  setTidal(dataRoot, plan.tidal && !prepare, identity);
  console.log(JSON.stringify({ dataRoot, webview, library, tracks: plan.tracks, prepare }));
}

main().catch((error) => {
  console.error(error.message);
  process.exitCode = 1;
});
