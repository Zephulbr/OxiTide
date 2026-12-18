// Serves a test updater manifest on 127.0.0.1 for the update flow smoke
// (spec `2026-12-18-oxitide-update-flow-design.md` §5, tiers B and C).
// usage: node scripts/smoke/update-server.mjs [--version X.Y.Z] [--bundle <dir>] [--port 8787]
//
// The manifest is built by make-manifest.mjs from the real release notes, as
// a release would carry it. `--version` is the version offered (default: the
// newest notes file).
//
// Tier B, a dev build and no installer: point the dev app here and make it
// act as an older install, then check for updates. A download fails (there
// is no file to fetch), which exercises the error path.
//   $env:OXITIDE_UPDATE_ENDPOINT = "http://127.0.0.1:8787/latest.json"
//   $env:OXITIDE_UPDATE_AS_VERSION = "1.1.14"
//   npm --prefix ui run app:dev
//
// Tier C, two locally signed release builds: `--bundle` is the newer build's
// `target/release/bundle` (with the .sig files). The manifest then carries
// their real signatures and this server hands out the installers.
import { createReadStream, readFileSync, readdirSync, statSync } from "node:fs";
import { createServer } from "node:http";
import { basename, join } from "node:path";
import { fileURLToPath } from "node:url";
import { buildManifest, releaseNotesFor } from "../release/make-manifest.mjs";
import { compareVersions, readNotesDir } from "../release/notes.mjs";

const ROOT = fileURLToPath(new URL("../..", import.meta.url));
const NOTES_DIR = join(ROOT, "docs", "release-notes");
const PLATFORMS = ["windows-x86_64", "windows-x86_64-nsis", "windows-x86_64-msi", "linux-x86_64", "linux-x86_64-appimage"];

function option(name, fallback) {
  const at = process.argv.indexOf(`--${name}`);
  return at >= 0 ? process.argv[at + 1] : fallback;
}

function walk(dir) {
  return readdirSync(dir).flatMap((entry) => {
    const full = join(dir, entry);
    return statSync(full).isDirectory() ? walk(full) : [full];
  });
}

const port = Number(option("port", "8787"));
const newest = readNotesDir(NOTES_DIR)
  .map((f) => f.version)
  .sort(compareVersions)
  .pop();
const version = option("version", newest);
const bundle = option("bundle", null);
const tag = `v${version}`;
const base = `http://127.0.0.1:${port}`;
const { notes, changelog } = releaseNotesFor(NOTES_DIR, tag);

/// Installer file name -> full path (tier C only).
const files = new Map();
let manifest;
if (bundle) {
  const all = walk(bundle);
  manifest = buildManifest({
    files: all,
    tag,
    repo: "local/test",
    notes,
    changelog,
    pubDate: new Date().toISOString(),
    readText: (path) => readFileSync(path, "utf8"),
  });
  for (const entry of Object.values(manifest.platforms)) {
    const name = entry.url.split("/").pop();
    files.set(name, all.find((path) => basename(path) === name));
    entry.url = `${base}/files/${name}`;
  }
} else {
  const entry = { signature: "test-signature", url: `${base}/files/none` };
  manifest = {
    version,
    notes,
    pub_date: new Date().toISOString(),
    platforms: Object.fromEntries(PLATFORMS.map((key) => [key, entry])),
    changelog,
  };
}

createServer((req, res) => {
  const url = new URL(req.url ?? "/", base);
  console.log(`${new Date().toLocaleTimeString()} ${req.method} ${url.pathname}`);
  if (url.pathname === "/latest.json") {
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify(manifest, null, 2));
    return;
  }
  const file = url.pathname.startsWith("/files/") ? files.get(url.pathname.slice(7)) : undefined;
  if (file) {
    res.writeHead(200, { "content-type": "application/octet-stream", "content-length": statSync(file).size });
    createReadStream(file).pipe(res);
    return;
  }
  res.writeHead(404).end();
}).listen(port, "127.0.0.1", () => {
  console.log(`offering OxiTide ${version} (${changelog.length} releases of notes) at ${base}/latest.json`);
  if (!bundle) console.log("no --bundle: a download will fail (tier B)");
});
