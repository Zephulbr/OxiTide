// Guards main, the released line (docs/release.md, "Branches"): a pull request
// into main must carry a final version (X.Y.Z, no suffix). release/2.x carries
// a 2.0.0-N prerelease version until 2.0 ships, so V2 work cannot reach main by
// accident; the 2.0 release itself (a final 2.0.0) passes. CI runs it on pull
// requests whose base is main (ci.yml, job `main-version`).
//   node scripts/release/check-main.mjs
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { workspaceVersion } from "./check-version.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");

/// Returns a problem message, or null when `version` may be merged into main.
export function mainProblem(version) {
  if (/^\d+\.\d+\.\d+$/.test(version)) return null;
  return `version ${version} is not a released version; main takes released versions only (V2 work stays on release/2.x until 2.0 ships, docs/release.md "Branches")`;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const version = workspaceVersion(readFileSync(join(root, "Cargo.toml"), "utf8"));
  const problem = mainProblem(version);
  if (problem !== null) {
    console.error(`error: ${problem}`);
    process.exit(1);
  }
  console.log(`ok: ${version} may go into main`);
}
