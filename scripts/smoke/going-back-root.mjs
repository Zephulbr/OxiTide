// Builds a scratch data root shaped like one OxiTide 2.0 converted, for the
// 1.2.1 going-back smoke, tier A (plan `2026-12-19-v1.2.1-going-back.md`).
// usage: node scripts/smoke/going-back-root.mjs <dir> [--no-backup | --bad-backup | --fresh] [--linux]
//
// The folder is emptied first. It holds 2.0-shaped files, `migration.json`, a
// 1.x backup with its manifest (`--no-backup`: none; `--bad-backup`: one file
// changed, so it is not offered; `--fresh`: 2.0's own start, no backup), audio
// cache files and logs. `--linux` puts the config files in the root itself.
// Then point a dev build at it (debug builds only):
//   $env:OXITIDE_GOING_BACK_ROOT = "<dir>"
//   npm --prefix ui run app:dev
// After a choice the app restarts into 1.x on your real data; check <dir>.
import { createHash } from "node:crypto";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

const args = process.argv.slice(2);
const dir = args.find((a) => !a.startsWith("--"));
if (!dir) {
  console.error("usage: going-back-root.mjs <dir> [--no-backup | --bad-backup | --fresh] [--linux]");
  process.exit(2);
}
const flag = (name) => args.includes(name);
const root = resolve(dir);
const config = flag("--linux") ? root : join(root, "config");

function put(base, rel, text) {
  const path = join(base, ...rel.split("/"));
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
}

rmSync(root, { recursive: true, force: true });
const v2 = {
  "config.toml": '[ui]\ntheme = "dark"\n\n[sources]\n\n[local]\nroots = ["D:/Music"]\n',
  "session.json": '{"queue":[{"track_id":"tidal:1"}]}',
  "history.jsonl": '{"track_id":"tidal:1"}\n',
  "library.db": "2.0 playlists",
  "updates.json": '{"notes_seen":"2.0.0"}',
  "cache/track_flags.json": '{"v2":true}',
  "cache/lyrics.json": "{}",
  "cache/1-max-test.fmp4": "audio",
  "cache/1-max-test.fmp4.meta": "meta",
  "cache/art/1.jpg": "thumbnail",
};
for (const [rel, text] of Object.entries(v2)) put(config, rel, text);
put(root, "logs/oxitide.log", "an earlier log\n");
put(root, "backups/daily-2026-12-18/library.db", "2.0 playlists");
put(root, "local.db", "2.0 local index");
put(
  root,
  "migration.json",
  JSON.stringify({
    version: 1,
    outcome: flag("--fresh") ? "fresh" : "migrated",
    at: "2026-12-02T09:31:00Z",
    app_version: "2.0.0",
    files: [],
  }),
);

if (!flag("--no-backup") && !flag("--fresh")) {
  const backup = join(root, "config.v1-backup-2026-12-02");
  const v1 = {
    "config.toml": '[ui]\ntheme = "light"\n',
    "session.json": '{"queue":[{"track_id":1}]}',
    "history.jsonl": '{"track_id":1}\n',
    "updates.json": '{"notes_seen":"1.2.0"}',
    "cache/track_flags.json": '{"v1":true}',
  };
  const files = Object.entries(v1).map(([path, text]) => {
    put(backup, path, text);
    return { path, size: Buffer.byteLength(text), sha256: createHash("sha256").update(text).digest("hex") };
  });
  put(
    backup,
    "manifest.json",
    JSON.stringify({ version: 1, created_at: "2026-12-02T09:30:00Z", app_version: "2.0.0", from: config, files, excluded: 3 }, null, 2),
  );
  if (flag("--bad-backup")) put(backup, "history.jsonl", "changed after the backup\n");
}

console.log(`converted root ready: ${root}`);
console.log(`  $env:OXITIDE_GOING_BACK_ROOT = "${root}"`);
