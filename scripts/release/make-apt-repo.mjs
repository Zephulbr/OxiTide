// Turns a release into an apt repository: a signed index of its .deb, attached
// to the release as two more files. Installed copies read them through
// releases/latest/download/ (spec 2026-12-27, LP-D2).
//   APT_SIGNING_KEY="$(cat key)" node scripts/release/make-apt-repo.mjs <artifactsDir> <outDir> <tag>
// Writes Packages and InRelease. A suffixed tag is a preview, which has no
// repository: nothing is written.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { identityFor } from "./identity.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
/// The public key every release .deb installs; the index must verify with it.
export const KEYRING = join(root, "crates/oxitide-app/linux/deb/oxitide-archive-keyring.gpg");

const digest = (algorithm, data) => createHash(algorithm).update(data).digest("hex");

/// The .deb's entry in Packages. `control` is what `dpkg-deb -f` prints. The
/// path is relative to `URIs` in postinst.sh (…/releases/) and names the tag, so
/// a download still works when the next release comes out in between.
export function packagesEntry({ control, name, tag, bytes }) {
  return [
    control.trimEnd(),
    `Filename: download/${tag}/${name}`,
    `Size: ${bytes.length}`,
    `SHA256: ${digest("sha256", bytes)}`,
    `SHA512: ${digest("sha512", bytes)}`,
    "",
  ].join("\n");
}

/// The index of the index: what gets signed. apt warns on every update unless
/// Codename is the `Suites` path in postinst.sh, without its last slash.
export function releaseFile({ packages, date }) {
  const bytes = Buffer.from(packages);
  return [
    "Origin: OxiTide",
    "Label: OxiTide",
    "Suite: stable",
    "Codename: latest/download",
    `Date: ${date.toUTCString().replace("GMT", "+0000")}`,
    "Architectures: amd64",
    "Description: OxiTide releases",
    "SHA256:",
    ` ${digest("sha256", bytes)} ${bytes.length} Packages`,
    "SHA512:",
    ` ${digest("sha512", bytes)} ${bytes.length} Packages`,
    "",
  ].join("\n");
}

/// Signs `text` with the armored private key and checks the result against
/// `keyring`, so a wrong secret fails here and not on every installed copy.
export function signInline(text, privateKey, keyring) {
  const home = mkdtempSync(join(tmpdir(), "oxigpg-"));
  const env = { ...process.env, GNUPGHOME: home };
  const run = (command, args, input) =>
    execFileSync(command, args, { env, input, stdio: ["pipe", "pipe", "pipe"] });
  try {
    run("gpg", ["--batch", "--quiet", "--import"], privateKey);
    const signed = run("gpg", ["--batch", "--quiet", "--digest-algo", "SHA512", "--clearsign"], text);
    run("gpgv", ["--quiet", "--keyring", keyring], signed);
    return signed;
  } finally {
    try {
      run("gpgconf", ["--kill", "all"]);
    } catch {
      // No agent to stop.
    }
    rmSync(home, { recursive: true, force: true });
  }
}

function debFiles(dir) {
  return readdirSync(dir, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile() && entry.name.endsWith(".deb"))
    .map((entry) => join(entry.parentPath, entry.name));
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [artifactsDir, outDir, tag] = process.argv.slice(2);
  if (!artifactsDir || !outDir || !tag) {
    console.error("usage: make-apt-repo.mjs <artifactsDir> <outDir> <tag>");
    process.exit(2);
  }
  if (identityFor(tag) === "preview") {
    console.log(`${tag} is a preview: no apt repository`);
    process.exit(0);
  }
  const privateKey = process.env.APT_SIGNING_KEY;
  if (!privateKey?.trim()) {
    console.error("error: APT_SIGNING_KEY is not set (docs/release.md, One-time setup)");
    process.exit(1);
  }
  const debs = debFiles(artifactsDir);
  if (debs.length !== 1) {
    console.error(`error: expected one .deb, found ${debs.length}`);
    process.exit(1);
  }
  const [deb] = debs;
  const packages = packagesEntry({
    control: execFileSync("dpkg-deb", ["-f", deb], { encoding: "utf8" }),
    name: basename(deb),
    tag,
    bytes: readFileSync(deb),
  });
  const signed = signInline(releaseFile({ packages, date: new Date() }), privateKey, KEYRING);
  mkdirSync(outDir, { recursive: true });
  writeFileSync(join(outDir, "Packages"), packages);
  writeFileSync(join(outDir, "InRelease"), signed);
  console.log(`wrote Packages and InRelease for ${basename(deb)}`);
}
