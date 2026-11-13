// Shared identity for Node tooling, mirroring crates/oxitide-app/src/identity.rs
// and the Windows paths config.rs derives from it. The perf and smoke scripts
// are PowerShell and use identity.ps1; this module exists so a Node test can
// read identity.rs's two tables and keep both script tables in agreement, and
// so a future Node tool has one place for the same names.
//
// Windows paths only: the perf harness and smoke helpers are Windows tools
// (docs/agents/perf.md).
import { win32 } from "node:path";
import { fileURLToPath } from "node:url";

// Both identities are built from the same Cargo package, so the binary and
// process names do not change with the identity; only the product name does.
export const EXE_NAME = "oxitide-app.exe";
export const PROCESS_NAME = "oxitide-app";

// ProductName is also the window title: both tauri.conf.json files use it
// for productName and the window title.
export const IDENTITIES = Object.freeze({
  preview: Object.freeze({
    name: "preview",
    productName: "OxiTide Preview",
    identifier: "org.codeberg.zephulbr.oxitide.preview",
    projectDirsName: "OxiTide Preview",
    keyringService: "oxitide-preview",
    remotePort: 47821,
    logPrefix: "oxitide-preview",
    mprisBusSuffix: "OxiTidePreview",
  }),
  release: Object.freeze({
    name: "release",
    productName: "OxiTide",
    identifier: "org.codeberg.zephulbr.oxitide",
    projectDirsName: "OxiTide",
    keyringService: "oxitide",
    remotePort: 47820,
    logPrefix: "oxitide",
    mprisBusSuffix: "OxiTide",
  }),
});

export function getIdentity(name, appDataRoot = process.env.APPDATA) {
  const identity = IDENTITIES[name];
  if (!identity) throw new Error(`unknown identity: ${name} (expected preview or release)`);
  if (!appDataRoot) throw new Error("APPDATA is not set; cannot derive the data root");
  const dataRoot = win32.join(appDataRoot, identity.projectDirsName);
  const configDir = win32.join(dataRoot, "config");
  return {
    ...identity,
    dataRoot,
    configDir,
    cacheDir: win32.join(configDir, "cache"),
    logsDir: win32.join(dataRoot, "logs"),
    exeName: EXE_NAME,
    processName: PROCESS_NAME,
  };
}

// Reads the two `pub const ...: Identity = Identity { ... };` tables out of
// identity.rs. Only the scalar fields are parsed; the entries/reason fields
// are not mirrored by the scripts.
export function parseIdentityTables(source) {
  const fields = {};
  for (const name of ["PREVIEW", "RELEASE"]) {
    const start = source.indexOf(`pub const ${name}: Identity = Identity {`);
    if (start < 0) throw new Error(`identity.rs has no ${name} table`);
    const end = source.indexOf("\n};", start);
    if (end < 0) throw new Error(`identity.rs's ${name} table is not closed`);
    const block = source.slice(start, end);
    const table = {};
    for (const match of block.matchAll(/(\w+):\s*(?:"([^"]*)"|(\d+)|(true|false))/g)) {
      const [, key, text, number, bool] = match;
      table[key] = text !== undefined ? text : number !== undefined ? Number(number) : bool === "true";
    }
    fields[name.toLowerCase()] = table;
  }
  return fields;
}

// `node scripts/lib/identity.mjs --json [--appdata <dir>]` prints both
// identities with their paths; scripts/lib/identity.test.ps1 compares its
// PowerShell table against this output.
if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const args = process.argv.slice(2);
  const index = args.indexOf("--appdata");
  const appDataRoot = index >= 0 ? args[index + 1] : process.env.APPDATA;
  const out = {};
  for (const name of Object.keys(IDENTITIES)) out[name] = getIdentity(name, appDataRoot);
  process.stdout.write(JSON.stringify(out, null, 2) + "\n");
}
