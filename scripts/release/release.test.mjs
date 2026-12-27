import assert from "node:assert/strict";
import { test } from "node:test";
import { buildManifest, checksumLines, releaseNotesFor } from "./make-manifest.mjs";
import { versionProblems, workspaceVersion } from "./check-version.mjs";
import { branchProblem, releaseBranch } from "./check-branch.mjs";
import { mainProblem } from "./check-main.mjs";
import { archPkgver, renderPkgbuild } from "./make-pkgbuild.mjs";
import { buildArgs, bundleProblems, identityFor, productName } from "./identity.mjs";
import { KEYRING, packagesEntry, releaseFile, signInline } from "./make-apt-repo.mjs";
import {
  CHANGELOG_LIMIT,
  compareVersions,
  headingProblems,
  isPrerelease,
  parseNotes,
  plainText,
  readNotesDir,
  sectionKind,
  selectEntries,
  toItem,
} from "./notes.mjs";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const NOTES_DIR = fileURLToPath(new URL("../../docs/release-notes/", import.meta.url));

const files = [
  "a/OxiTide_0.3.0_x64-setup.exe",
  "a/OxiTide_0.3.0_x64-setup.exe.sig",
  "a/OxiTide_0.3.0_x64_en-US.msi",
  "a/OxiTide_0.3.0_x64_en-US.msi.sig",
  "b/OxiTide_0.3.0_amd64.AppImage",
  "b/OxiTide_0.3.0_amd64.AppImage.sig",
  "b/OxiTide_0.3.0_amd64.deb",
];
const readText = (path) => `sig-of-${path.split("/").pop()}\n`;

test("manifest maps bundles to platform keys with trimmed signatures", () => {
  const manifest = buildManifest({
    files,
    tag: "v0.3.0",
    repo: "o/r",
    notes: "n",
    pubDate: "2026-10-13T00:00:00.000Z",
    readText,
  });
  assert.equal(manifest.version, "0.3.0");
  assert.deepEqual(Object.keys(manifest.platforms).sort(), [
    "linux-x86_64",
    "linux-x86_64-appimage",
    "windows-x86_64",
    "windows-x86_64-msi",
    "windows-x86_64-nsis",
  ]);
  const nsis = manifest.platforms["windows-x86_64"];
  assert.equal(nsis.signature, "sig-of-OxiTide_0.3.0_x64-setup.exe.sig");
  assert.equal(
    nsis.url,
    "https://github.com/o/r/releases/download/v0.3.0/OxiTide_0.3.0_x64-setup.exe",
  );
  assert.equal(manifest.platforms["windows-x86_64-nsis"], nsis);
  assert.ok(manifest.platforms["windows-x86_64-msi"].url.endsWith(".msi"));
});

test("a bundle without its signature is an error", () => {
  assert.throws(
    () =>
      buildManifest({
        files: files.filter((f) => !f.endsWith("setup.exe.sig")),
        tag: "v0.3.0",
        repo: "o/r",
        notes: "",
        pubDate: "",
        readText,
      }),
    /missing signature for OxiTide_0.3.0_x64-setup.exe/,
  );
});

test("no bundles is an error", () => {
  assert.throws(
    () => buildManifest({ files: ["x/readme.txt"], tag: "v1.0.0", repo: "o/r", notes: "", pubDate: "", readText }),
    /no updater bundles/,
  );
});

test("checksums cover installers only, sorted by name", () => {
  const lines = checksumLines(files, (file) => `h(${file.split("/").pop()})`);
  assert.deepEqual(lines, [
    "h(OxiTide_0.3.0_amd64.AppImage)  OxiTide_0.3.0_amd64.AppImage",
    "h(OxiTide_0.3.0_amd64.deb)  OxiTide_0.3.0_amd64.deb",
    "h(OxiTide_0.3.0_x64-setup.exe)  OxiTide_0.3.0_x64-setup.exe",
    "h(OxiTide_0.3.0_x64_en-US.msi)  OxiTide_0.3.0_x64_en-US.msi",
  ]);
});

test("version check accepts a tag matching Cargo.toml", () => {
  assert.deepEqual(versionProblems("v0.3.0", "0.3.0"), []);
  assert.deepEqual(versionProblems("v0.3.0", "0.3.0", { "ui/package.json": undefined }), []);
  assert.deepEqual(versionProblems("v1.0.0-rc.1", "1.0.0-rc.1"), []);
});

test("version check reports a mismatch and bad tags", () => {
  assert.match(versionProblems("v0.3.0", "0.2.0")[0], /Cargo\.toml version is 0\.2\.0, tag is 0\.3\.0/);
  assert.match(versionProblems("0.3.0", "0.3.0")[0], /not of the form/);
});

test("version check rejects a version outside Cargo.toml", () => {
  const problems = versionProblems("v0.3.0", "0.3.0", {
    "crates/oxitide-app/tauri.conf.json": "0.3.0",
    "ui/package.json": "0.1.0",
  });
  assert.equal(problems.length, 2);
  assert.match(problems[0], /tauri\.conf\.json sets version 0\.3\.0/);
  assert.match(problems[1], /ui\/package\.json sets version 0\.1\.0/);
});

test("archPkgver drops the tag prefix and prerelease hyphens", () => {
  assert.equal(archPkgver("v0.4.0"), "0.4.0");
  assert.equal(archPkgver("v1.0.0-rc.1"), "1.0.0rc.1");
  assert.equal(archPkgver("v0.0.0-test-2"), "0.0.0test2");
  assert.throws(() => archPkgver("0.4.0"), /not of the form/);
});

test("the AUR template renders to the tagged source", () => {
  const template = readFileSync(new URL("../../packaging/aur/PKGBUILD.in", import.meta.url), "utf8");
  const pkgbuild = renderPkgbuild(template, "v1.0.0-rc.1");
  assert.match(pkgbuild, /^pkgver=1\.0\.0rc\.1$/m);
  assert.match(pkgbuild, /^_tag=v1\.0\.0-rc\.1$/m);
  assert.match(pkgbuild, /^source=\("\$pkgname::git\+\$url\.git#tag=\$_tag"\)$/m);
  // makepkg clones anonymously: the url must be the public host the tag is pushed to.
  assert.match(pkgbuild, /^url="https:\/\/github\.com\/Zephulbr\/OxiTide"$/m);
  assert.doesNotMatch(pkgbuild, /@[A-Z]+@|#commit=/);
});

test("the AUR recipe builds the tag's identity", () => {
  const template = readFileSync(new URL("../../packaging/aur/PKGBUILD.in", import.meta.url), "utf8");
  assert.match(
    renderPkgbuild(template, "v2.0.0"),
    /tauri build --no-bundle --features oxitide-app\/release-identity --config crates\/oxitide-app\/tauri\.identity-release\.conf\.json$/m,
  );
  assert.match(renderPkgbuild(template, "v2.0.0-4"), /tauri build --no-bundle$/m);
});

test("the AUR package keeps clear of the other OxiTide", () => {
  const read = (path) => readFileSync(new URL(`../../packaging/aur/${path}`, import.meta.url), "utf8");
  const recipe = read("PKGBUILD.in");
  assert.match(recipe, /^pkgname=oxitide-zephulbr$/m);
  // The other player owns /usr/bin/oxitide; the .deb's names are free.
  assert.doesNotMatch(recipe, /\$pkgdir\S*\/oxitide(\.\w+)?"/);
  const installed = [...recipe.matchAll(/"\$pkgdir\/usr\/(?:bin|share\/icons\/\S+\/apps)\/([^"]+)"/g)].map((match) => match[1]);
  assert.deepEqual([...new Set(installed)].sort(), ["oxitide-app", "oxitide-app.png"]);
  const desktop = read("oxitide.desktop");
  assert.match(desktop, /^Exec=oxitide-app %u$/m);
  assert.match(desktop, /^Icon=oxitide-app$/m);
  assert.match(desktop, /^StartupWMClass=oxitide-app$/m);
});

test("a CRLF template renders with LF line endings", () => {
  assert.equal(renderPkgbuild("pkgver=@PKGVER@\r\n_tag=@TAG@\r\nbuild @IDENTITY@\r\n", "v1.0.0-1"), "pkgver=1.0.01\n_tag=v1.0.0-1\nbuild\n");
});

test("a template missing or repeating a placeholder is an error", () => {
  assert.throws(() => renderPkgbuild("pkgver=@PKGVER@\n", "v1.0.0"), /@TAG@ exactly once/);
  assert.throws(() => renderPkgbuild("@PKGVER@ @PKGVER@ @TAG@ @IDENTITY@", "v1.0.0"), /@PKGVER@ exactly once/);
});

test("workspaceVersion reads [workspace.package] only", () => {
  const toml = `[workspace]\nmembers = []\n\n[workspace.package]\nversion = "1.2.3"\nedition = "2021"\n\n[workspace.dependencies]\nfoo = { version = "9" }\n`;
  assert.equal(workspaceVersion(toml), "1.2.3");
  assert.throws(() => workspaceVersion("[package]\nversion = \"1\"\n"), /workspace\.package/);
});

test("releaseBranch maps a tag's major to its release branch", () => {
  assert.equal(releaseBranch("v1.1.1"), "release/1.x");
  assert.equal(releaseBranch("v2.0.0-rc.1"), "release/2.x");
  assert.equal(releaseBranch("v0.0.0-test"), "release/0.x");
  assert.equal(releaseBranch("1.1.1"), null);
  assert.equal(releaseBranch("v1.1"), null);
});

test("branch check rejects a tag off its existing release branch", () => {
  assert.equal(branchProblem("v1.1.1", true, true), null);
  assert.match(branchProblem("v1.1.1", true, false), /not on release\/1\.x; 1\.x releases/);
  assert.equal(branchProblem("v2.0.0", false, false), null);
  assert.match(branchProblem("main", false, false), /not of the form/);
});

test("every release notes file parses for the app", () => {
  const files = readNotesDir(NOTES_DIR);
  assert.ok(files.length >= 19, "the notes directory was found");
  for (const { version, markdown } of files) {
    const entry = parseNotes(markdown, version);
    assert.ok(entry.summary.length > 20, `${version} has a summary`);
    // 2.0 preview notes are a GitHub announcement in prose (no headings):
    // stable installs never list another version's preview (selectEntries).
    if (!isPrerelease(version)) assert.ok(entry.sections.length > 0, `${version} has a section`);
    const all = JSON.stringify(entry);
    assert.doesNotMatch(all, /unofficial, third-party|SHA256SUMS|SmartScreen/, `${version} keeps GitHub-only text out`);
    assert.deepEqual(headingProblems(markdown, version), [], `${version} headings`);
  }
});

test("headings map onto New, Improvements and Fixes", () => {
  assert.equal(sectionKind("New"), "new");
  assert.equal(sectionKind("New on Home"), "new");
  assert.equal(sectionKind("Languages"), "new");
  assert.equal(sectionKind("What's in 1.0"), "new");
  assert.equal(sectionKind("Improvements"), "improvements");
  assert.equal(sectionKind("Changes"), "improvements");
  assert.equal(sectionKind("Fixes"), "fixes");
  for (const dropped of ["Install", "Known limits", "Known limits and Linux", "Linux: work in progress", "Performance"]) {
    assert.equal(sectionKind(dropped), null, dropped);
  }
});

test("a parenthesised issue reference becomes a chip", () => {
  const url = (n) => `https://github.com/o/r/issues/${n}`;
  assert.deepEqual(toItem(`**Long titles** ([#54](${url(54)})). A title fades.`), {
    text: "**Long titles**. A title fades.",
    issues: [54],
  });
  assert.deepEqual(toItem(`It waited ([#7](${url(7)}), [#8](${url(8)})). Now it plays.`), {
    text: "It waited. Now it plays.",
    issues: [7, 8],
  });
  // A link that is part of the sentence stays where it is.
  assert.deepEqual(toItem(`See [#9](${url(9)}) for more.`), { text: `See [#9](${url(9)}) for more.`, issues: [] });
});

test("parseNotes keeps the summary, Before you update and the shown sections", () => {
  const md = [
    "OxiTide 2.0 plays your own files.",
    "",
    "> OxiTide is an unofficial, third-party project.",
    "",
    "## Before you update",
    "",
    "The first start moves your library to a new format.",
    "",
    "## Fixes",
    "",
    "- **A fix.** Wrapped",
    "  over two lines.",
    "",
    "## New",
    "",
    "- **Local files.** Add folders.",
    "### Also new",
    "- **Tags.** Edit them.",
    "",
    "## Known limits and Linux",
    "",
    "- Not shown.",
    "### Not shown either",
    "- Nope.",
    "",
    "## Install",
    "",
    "| a | b |",
    "|---|---|",
  ].join("\r\n");
  const entry = parseNotes(md, "2.0.0");
  assert.equal(entry.summary, "OxiTide 2.0 plays your own files.");
  assert.deepEqual(entry.before, ["The first start moves your library to a new format."]);
  assert.deepEqual(
    entry.sections.map((s) => [s.kind, s.items.map((i) => i.text)]),
    [
      ["new", ["**Local files.** Add folders.", "**Tags.** Edit them."]],
      ["fixes", ["**A fix.** Wrapped over two lines."]],
    ],
    "kinds in order, same kinds merged, wrapped lines joined, dropped parents drop their sub-headings",
  );
});

test("from 1.2.0 on, notes use only the app's headings", () => {
  const md = "Summary.\n\n## Changes\n\n- x\n\n### Sub\n\n## Fixes\n\n## Install\n\n## Known limits and Linux\n";
  assert.deepEqual(headingProblems(md, "1.1.9"), [], "published files are never checked");
  const problems = headingProblems(md, "1.2.0");
  assert.equal(problems.length, 2);
  assert.match(problems[0], /heading "Changes"/);
  assert.match(problems[1], /sub-heading "Sub"/);
  assert.deepEqual(headingProblems("S.\n\n## Before you update\n\n## New\n\n## Improvements\n", "2.0.0"), []);
});

test("versions compare numerically, prereleases before their release", () => {
  assert.ok(compareVersions("1.10.0", "1.9.9") > 0);
  assert.ok(compareVersions("1.1.16", "1.1.9") > 0);
  assert.ok(compareVersions("2.0.0-1", "2.0.0") < 0);
  assert.ok(compareVersions("2.0.0-2", "2.0.0-10") < 0);
  assert.ok(compareVersions("2.0.0-0", "1.9.9") > 0);
  assert.equal(compareVersions("1.2.0", "1.2.0"), 0);
  assert.throws(() => compareVersions("1.2", "1.2.0"), /not a version/);
});

test("selectEntries is newest first, capped, without others' prereleases", () => {
  const entries = ["1.1.9", "1.1.10", "2.0.0-1", "2.0.0-2", "1.2.0", "2.0.0", "2.1.0"].map((version) => ({ version }));
  const pick = (upTo, limit) => selectEntries(entries, upTo, limit).map((e) => e.version);
  assert.deepEqual(pick("2.0.0"), ["2.0.0", "1.2.0", "1.1.10", "1.1.9"]);
  assert.deepEqual(pick("2.0.0-2"), ["2.0.0-2", "1.2.0", "1.1.10", "1.1.9"], "a prerelease build keeps its own");
  assert.deepEqual(pick("1.2.0", 2), ["1.2.0", "1.1.10"]);
});

test("plainText is readable where pre-1.2 installs show it", () => {
  const entry = parseNotes(
    "OxiTide 1.2.0 shows **what's new**.\n\n## New\n\n- **Notes** ([#3](https://github.com/o/r/issues/3)). See `Settings` and [GitHub](https://github.com).\n",
    "1.2.0",
  );
  assert.equal(plainText(entry), "OxiTide 1.2.0 shows what's new.\n\nNew\n- Notes. See Settings and GitHub. (#3)");
});

test("the manifest carries the tag's notes and the newest releases", () => {
  const dir = mkdtempSync(join(tmpdir(), "oxitide-notes-"));
  try {
    for (let patch = 0; patch < CHANGELOG_LIMIT + 3; patch += 1) {
      writeFileSync(join(dir, `v1.1.${patch}.md`), `OxiTide 1.1.${patch} fixes a thing.\n\n## Fixes\n\n- **Fix ${patch}.** Done.\n`);
    }
    writeFileSync(join(dir, "v2.0.0-1.md"), "A prerelease.\n\n## New\n\n- x\n");
    writeFileSync(join(dir, "README.md"), "not a release");
    const { notes, changelog } = releaseNotesFor(dir, "v1.1.17");
    assert.match(notes, /^OxiTide 1\.1\.17 fixes a thing\.\n\nFixes\n- Fix 17\. Done\.$/);
    assert.equal(changelog.length, CHANGELOG_LIMIT);
    assert.equal(changelog[0].version, "1.1.17");
    assert.equal(changelog.at(-1).version, `1.1.${17 - CHANGELOG_LIMIT + 1}`);

    const missing = releaseNotesFor(dir, "v1.1.99");
    assert.equal(missing.notes, "OxiTide 1.1.99", "no file for the tag keeps the old line");

    const manifest = buildManifest({ files, tag: "v0.3.0", repo: "o/r", notes, changelog, pubDate: "", readText });
    assert.equal(manifest.changelog, changelog);
    const plain = buildManifest({ files, tag: "v0.3.0", repo: "o/r", notes: "n", pubDate: "", readText });
    assert.equal("changelog" in plain, false);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("releases pass the notes to the manifest and never use the smoke overlay", () => {
  const workflow = readFileSync(new URL("../../.github/workflows/release.yml", import.meta.url), "utf8");
  assert.match(workflow, /make-manifest\.mjs[^\n]*--notes-dir docs\/release-notes/);
  assert.doesNotMatch(workflow, /tauri\.smoke\.conf/);
});

test("main takes released versions only", () => {
  assert.equal(mainProblem("1.1.12"), null);
  assert.equal(mainProblem("2.0.0"), null, "the 2.0 release itself");
  assert.match(mainProblem("2.0.0-0"), /not a released version/, "V2 before it ships");
  assert.match(mainProblem("1.2.0-1"), /not a released version/);
});

test("a final tag builds the release identity, a suffixed one the preview", () => {
  assert.equal(identityFor("v2.0.0"), "release");
  assert.equal(identityFor("v2.0.0-4"), "preview");
  assert.throws(() => identityFor("2.0.0"), /not of the form/);
  assert.deepEqual(buildArgs("v2.0.0-4"), []);
  // Both halves of the switch, and files that exist.
  const args = buildArgs("v2.0.0");
  assert.deepEqual(args.slice(0, 3), ["--features", "oxitide-app/release-identity", "--config"]);
  assert.ok(readFileSync(new URL(`../../${args[3]}`, import.meta.url), "utf8").includes("identifier"));
  assert.ok(args.every((arg) => !arg.includes(" ")), "the workflow splits the line on spaces");
  assert.equal(productName("v2.0.0"), "OxiTide");
  assert.equal(productName("v2.0.0-4"), "OxiTide Preview");
});

test("bundles of the other identity or version are refused", () => {
  const release = ["nsis/OxiTide_2.0.0_x64-setup.exe", "nsis/OxiTide_2.0.0_x64-setup.exe.sig", "msi/OxiTide_2.0.0_x64_en-US.msi"];
  const preview = ["nsis/OxiTide Preview_2.0.0_x64-setup.exe"];
  assert.deepEqual(bundleProblems(release, "v2.0.0", "OxiTide"), []);
  assert.match(bundleProblems(preview, "v2.0.0", "OxiTide")[0], /not a bundle of "OxiTide" v2\.0\.0/);
  assert.match(bundleProblems(release, "v2.0.0-4", "OxiTide Preview")[0], /not a bundle of "OxiTide Preview"/);
  assert.equal(bundleProblems(release, "v2.0.1", "OxiTide").length, 2);
  assert.deepEqual(bundleProblems(["nsis/readme.txt"], "v2.0.0", "OxiTide"), ["no bundles found"]);
});

test("the release workflow passes the identity to the build and checks the result", () => {
  const workflow = readFileSync(new URL("../../.github/workflows/release.yml", import.meta.url), "utf8");
  assert.match(workflow, /identity=\$\(node scripts\/release\/identity\.mjs "\$GITHUB_REF_NAME"\)/);
  assert.match(workflow, /app:build -- --config crates\/oxitide-app\/tauri\.release\.conf\.json \$identity$/m);
  assert.match(workflow, /identity\.mjs "\$GITHUB_REF_NAME" --check target\/release\/bundle/);
});

const APP = fileURLToPath(new URL("../../crates/oxitide-app/", import.meta.url));
const appConfig = (name) => JSON.parse(readFileSync(join(APP, name), "utf8"));
const releaseDeb = () => appConfig("tauri.identity-release.conf.json").bundle.linux.deb;
const onLinux = { skip: process.platform !== "linux" && "needs sh, gpg and gpgv" };

test("the apt index names the tag's own download and its hashes", () => {
  const bytes = Buffer.from("a deb");
  const entry = packagesEntry({
    control: "Package: oxi-tide\nVersion: 2.0.0\nDescription: One\n Two\n",
    name: "OxiTide_2.0.0_amd64.deb",
    tag: "v2.0.0",
    bytes,
  });
  const sha256 = createHash("sha256").update(bytes).digest("hex");
  assert.match(entry, /^Package: oxi-tide\nVersion: 2\.0\.0\nDescription: One\n Two\nFilename: /);
  assert.ok(entry.includes("\nFilename: download/v2.0.0/OxiTide_2.0.0_amd64.deb\nSize: 5\n"));
  assert.ok(entry.includes(`\nSHA256: ${sha256}\n`));
  assert.ok(entry.endsWith("\n"));

  const release = releaseFile({ packages: entry, date: new Date("2027-01-02T03:04:05Z") });
  const index = createHash("sha256").update(entry).digest("hex");
  assert.ok(release.includes("\nDate: Sat, 02 Jan 2027 03:04:05 +0000\n"));
  assert.ok(release.includes(`\nSHA256:\n ${index} ${entry.length} Packages\n`));
});

test("the apt index is signed, and only with the key the .deb installs", onLinux, () => {
  const dir = mkdtempSync(join(tmpdir(), "oxiapt-"));
  const env = { ...process.env, GNUPGHOME: dir };
  const gpg = (...args) => execFileSync("gpg", ["--batch", "--quiet", ...args], { env, stdio: ["ignore", "pipe", "ignore"] });
  try {
    gpg("--passphrase", "", "--quick-gen-key", "test", "ed25519", "sign", "never");
    const secret = gpg("--armor", "--export-secret-keys");
    const keyring = join(dir, "test.gpg");
    writeFileSync(keyring, gpg("--export"));
    assert.match(signInline("Origin: OxiTide\n", secret, keyring).toString(), /BEGIN PGP SIGNED MESSAGE/);
    assert.throws(() => signInline("Origin: OxiTide\n", secret, KEYRING));
  } finally {
    execFileSync("gpgconf", ["--kill", "all"], { env });
    rmSync(dir, { recursive: true, force: true });
  }
});

test("the .deb registers the repository, and keeps out of the way after that", onLinux, () => {
  const deb = releaseDeb();
  const dpkgRoot = mkdtempSync(join(tmpdir(), "oxideb-"));
  const sources = join(dpkgRoot, "etc/apt/sources.list.d/oxitide.sources");
  const run = (script, ...args) =>
    execFileSync("sh", [join(APP, script), ...args], { env: { ...process.env, DPKG_ROOT: dpkgRoot } });
  try {
    // No apt on this system: nothing to do, and no error.
    run(deb.postInstallScript, "configure", "");
    assert.ok(!existsSync(sources));

    mkdirSync(join(dpkgRoot, "etc/apt/sources.list.d"), { recursive: true });
    run(deb.postInstallScript, "configure", "1.2.1");
    const written = readFileSync(sources, "utf8");
    const { pathname } = new URL(appConfig("tauri.conf.json").plugins.updater.endpoints[0]);
    const [, base] = /^(.*\/releases\/)latest\/download\/latest\.json$/.exec(pathname);
    assert.ok(written.includes(`\nURIs: https://github.com${base}\nSuites: latest/download/\n`));
    // apt compares the two and warns on every update when they differ.
    const release = releaseFile({ packages: "", date: new Date() });
    assert.ok(release.includes("\nCodename: latest/download\n"));
    const [, keyring] = /\nSigned-By: (.+)\n/.exec(written);
    assert.equal(join(APP, deb.files[keyring]), KEYRING);

    const edited = written.replace("Enabled: yes", "Enabled: no");
    writeFileSync(sources, edited);
    run(deb.postRemoveScript, "upgrade", "2.0.1");
    run(deb.postInstallScript, "configure", "2.0.0");
    assert.equal(readFileSync(sources, "utf8"), edited);

    run(deb.postRemoveScript, "remove");
    assert.ok(!existsSync(sources));
  } finally {
    rmSync(dpkgRoot, { recursive: true, force: true });
  }
});

test("the release .deb replaces the preview's, which has no repository", () => {
  // Tauri's package name: the product name in kebab case.
  const preview = productName("v2.0.0-1").replace(/([a-z])([A-Z])/g, "$1-$2").replaceAll(" ", "-").toLowerCase();
  assert.equal(preview, "oxi-tide-preview");
  assert.deepEqual(releaseDeb().conflicts, [preview]);
  assert.deepEqual(releaseDeb().replaces, [preview]);
  const shared = appConfig("tauri.linux.conf.json").bundle.linux.deb;
  assert.equal(shared.postInstallScript, undefined);
  assert.equal(shared.files, undefined);
});

test("the release workflow attaches the apt repository", () => {
  const workflow = readFileSync(new URL("../../.github/workflows/release.yml", import.meta.url), "utf8");
  assert.match(workflow, /APT_SIGNING_KEY: \$\{\{ secrets\.APT_SIGNING_KEY \}\}\s+run: node scripts\/release\/make-apt-repo\.mjs artifacts out "\$GITHUB_REF_NAME"/);
  assert.match(workflow, /apt=\(out\/InRelease out\/Packages\)/);
  assert.match(workflow, /gh release create[\s\S]*"\$\{apt\[@\]\}"/);
});
