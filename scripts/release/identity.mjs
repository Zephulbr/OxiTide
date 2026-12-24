// Which identity a tag builds (spec V2-D3/V2-D4; docs/release.md, "Identity"):
// a final tag (v2.0.0) is the release, OxiTide; a suffixed one (v2.0.0-4) is
// OxiTide Preview, which installs beside it. The switch has two halves, the
// cargo feature and the Tauri overlay, and both must be passed to
// `tauri build`: without them a final tag would ship the preview.
//   node scripts/release/identity.mjs v2.0.0
//     prints the extra `tauri build` arguments (nothing for a preview)
//   node scripts/release/identity.mjs v2.0.0 --check target/release/bundle
//     fails unless every bundle found there carries the tag's product name
import { readdirSync, readFileSync, statSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");

export const RELEASE_FEATURE = "oxitide-app/release-identity";
export const RELEASE_OVERLAY = "crates/oxitide-app/tauri.identity-release.conf.json";
const PREVIEW_CONFIG = "crates/oxitide-app/tauri.conf.json";

/// "release" for vX.Y.Z, "preview" for vX.Y.Z-suffix. Accepts the same tags as
/// check-version.mjs.
export function identityFor(tag) {
  const match = /^v\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.exec(tag);
  if (!match) throw new Error(`tag "${tag}" is not of the form vX.Y.Z[-pre]`);
  return match[1] === undefined ? "release" : "preview";
}

/// The `tauri build` arguments that select the tag's identity. None holds a
/// space, so a shell may split the printed line.
export function buildArgs(tag) {
  if (identityFor(tag) === "preview") return [];
  return ["--features", RELEASE_FEATURE, "--config", RELEASE_OVERLAY];
}

/// The product name in the config file that decides it for the tag's identity.
export function productName(tag, read = (file) => readFileSync(join(root, file), "utf8")) {
  const file = identityFor(tag) === "release" ? RELEASE_OVERLAY : PREVIEW_CONFIG;
  return JSON.parse(read(file)).productName;
}

const BUNDLE = /\.(exe|msi|deb|AppImage)$/;

/// Problems with the bundles built for `tag`; empty means they carry its
/// product name. Tauri names each `<product name>_<version>_<arch>…`.
export function bundleProblems(files, tag, product) {
  const bundles = files.map((file) => basename(file)).filter((name) => BUNDLE.test(name));
  if (bundles.length === 0) return ["no bundles found"];
  const prefix = `${product}_${tag.replace(/^v/, "")}_`;
  return bundles
    .filter((name) => !name.startsWith(prefix))
    .map((name) => `${name} is not a bundle of "${product}" ${tag}`);
}

/// The bundles themselves, one folder per kind (nsis/, msi/, deb/, appimage/).
/// Not deeper: deb/ and appimage/ also hold the staged package trees.
function bundleFiles(dir) {
  return readdirSync(dir)
    .map((kind) => join(dir, kind))
    .filter((path) => statSync(path).isDirectory())
    .flatMap((path) => readdirSync(path).map((name) => join(path, name)))
    .filter((path) => statSync(path).isFile());
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [tag, flag, dir] = process.argv.slice(2);
  if (!tag || (flag !== undefined && (flag !== "--check" || !dir))) {
    console.error("usage: identity.mjs <tag> [--check <bundle dir>]");
    process.exit(2);
  }
  if (flag === undefined) {
    console.log(buildArgs(tag).join(" "));
  } else {
    const product = productName(tag);
    const problems = bundleProblems(bundleFiles(dir), tag, product);
    if (problems.length > 0) {
      for (const problem of problems) console.error(`error: ${problem}`);
      process.exit(1);
    }
    console.log(`ok: the bundles are "${product}"`);
  }
}
