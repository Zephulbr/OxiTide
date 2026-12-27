# Cutting a release

Track 12 (spec `superpowers/specs/2026-10-13-oxitide-track12-distribution-design.md`). Releases are
built by `.github/workflows/release.yml` from a version tag; nothing is uploaded from a dev machine.

## One-time setup

1. **Update-signing key.** Already generated for this repo with
   `npm --prefix ui exec -- tauri signer generate -w ~/.tauri/oxitide.key -p ""`.
   The public half is committed in `crates/oxitide-app/tauri.conf.json` (`plugins.updater.pubkey`).
   - **Back up `~/.tauri/oxitide.key` somewhere safe (password manager).** If it is lost, installed
     copies can never update again and users must reinstall by hand.
   - The key has an empty password. Add only the secret `TAURI_SIGNING_PRIVATE_KEY` (the file's
     contents); GitHub does not allow empty secrets, so leave `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`
     unset — the workflow passes it through as empty.
   - Set it with `gh secret set TAURI_SIGNING_PRIVATE_KEY --body "$((Get-Content ~/.tauri/oxitide.key -Raw).Trim())"`
     (PowerShell). **Do not pipe the file into `gh secret set` from Windows PowerShell 5.1**: it
     prepends a UTF-8 byte-order mark and the build fails with "failed to decode base64 secret key:
     Invalid symbol 239".
2. **Package-signing key.** The Linux `.deb` updates from an apt repository that is part of each release, signed with a
   GPG key of its own (spec `superpowers/specs/2026-12-27-oxitide-linux-packages-design.md`). The public half is
   `crates/oxitide-app/linux/deb/oxitide-archive-keyring.gpg`; the private half is `~/.tauri/oxitide-apt.key` and the
   secret `APT_SIGNING_KEY`. It has no password and does not expire.
   - **Back `~/.tauri/oxitide-apt.key` up beside the update-signing key.** If it is lost, every installed `.deb` refuses
     the next release's index, and users must install a newer one by hand.
   - Set it with `gh secret set APT_SIGNING_KEY < ~/.tauri/oxitide-apt.key`.
3. **Repository slug.** The updater endpoint in `tauri.conf.json` assumes
   `github.com/Zephulbr/OxiTide`, and so does the apt source in `crates/oxitide-app/linux/deb/postinst.sh`. Change both
   if the repository lives elsewhere.
4. **Actions permissions.** Settings → Actions → General: workflows may create releases
   (the `publish` job asks for `contents: write` itself).

## Release steps

1. Bump `version` in the workspace `Cargo.toml` (`[workspace.package]`) — the only place the
   version lives — and refresh `Cargo.lock` (any `cargo build`/`cargo check` does it). Commit, push
   the release branch (`release/1.x` for 1.x, see Branches), and wait for CI to pass. A red run is not noise: if a test is flaky, fix it (or
   record why not) before tagging. The release workflow re-runs the gates on the tag anyway
   (step 3), so a red commit cannot ship.
   - `tauri.conf.json` has no `version` on purpose: Tauri then uses `Cargo.toml`'s, and the Rust
     code (updater, lyrics user agent) reads the same value through `CARGO_PKG_VERSION`.
     `ui/package.json` has none either. The release check fails if either file gains one.
2. `git tag -a vX.Y.Z -m "OxiTide X.Y.Z"`, then push the tag to **GitHub** (Actions and the
   releases live there) and to the Codeberg mirror. Remote names depend on the clone: in the
   owner's, `github` is GitHub and `origin` is Codeberg, so
   `git push github vX.Y.Z; git push origin vX.Y.Z`. Check with `git remote -v`. Make the tag
   annotated from the start: re-creating it starts a second release run.
3. The workflow checks the tag against `Cargo.toml`, runs the full CI gates on the tagged commit
   (job `gates`, the same jobs as `ci.yml`; nothing is built if they fail), builds Windows (NSIS,
   MSI) and Linux (deb, AppImage) bundles, signs the updater artifacts, and creates a **draft**
   release containing
   the bundles, `latest.json`, `SHA256SUMS.txt`, the apt index (`InRelease` and `Packages`, by `make-apt-repo.mjs`;
   not for a preview), and the AUR `PKGBUILD` (rendered from
   `packaging/aur/PKGBUILD.in` by `make-pkgbuild.mjs`, building the tagged source).
   The notes come from `docs/release-notes/vX.Y.Z.md` when that file exists at the tag (write it
   before tagging, see "Release notes" below), otherwise GitHub generates a list of changes.
4. Smoke the draft's installer on a clean machine, edit the notes if needed, then **publish**.
   Publishing is what makes `…/releases/latest/download/latest.json` resolve — installed copies
   only see the update after this step (from 2.0 on, apt too). **For a 1.x release after 2.0, read
   "A 1.x release is never Latest" below first.**
5. Record the evidence in the release's gate note: the release run id, and for any gate item
   backed by a machine record, that record's id (a perf corpus id with `check.mjs`'s exit code, a
   CI run id). A tick without its id does not count as evidence (`AGENTS.md`, Workflow).

## A 1.x release is never Latest

**Once 2.0.0 is published, no 1.x release may be marked "Latest" on GitHub.** Everything that updates reads
`releases/latest/download/`, so a 1.x release there takes the place of 2.x:

- `apt update` reports an error on every installed 2.0 `.deb`, because a 1.x release has no apt index.
- The app's updater reads 1.x's manifest, so nobody hears of a newer 2.x until it is put right.

Publish it without the mark: clear **Set as the latest release** on the draft, or run

    gh release edit v1.Y.Z --draft=false --latest=false

If it happened anyway, `gh release edit v2.Y.Z --latest` on the newest 2.x release puts it back. The price is that 1.x
installs are not offered a 1.x fix in the app, only 2.x: whoever stays on 1.x downloads the fix by hand.

## Release notes

`docs/release-notes/vX.Y.Z.md` is the GitHub release body **and** what the app shows (spec
`superpowers/specs/2026-12-18-oxitide-update-flow-design.md`). Write it before tagging, in this
shape:

```markdown
OxiTide X.Y.Z <one or two sentences: what this release is about>.

> OxiTide is an unofficial, third-party project. …

## Before you update        (only when an update needs a warning, e.g. a one-way migration)

## New
- **Lead.** What you can do now. Issue links go after the lead: **Lead** ([#54](…)).

## Improvements
- **Lead.** What works better.

## Fixes
- **Lead.** What was wrong and is fixed.

## Install
…
## Known limits and Linux
…
```

- From 1.2.0 on, only those headings are allowed (and no `###`); `release.test.mjs` fails
  otherwise. Leave out a section that has nothing in it. Older files are not rewritten: the
  app maps their headings (`Changes` → Improvements, feature names → New).
- The app shows the summary, Before you update and the three sections; the disclaimer,
  Install, Known limits and tables stay on GitHub. An issue link in parentheses becomes a
  chip at the end of its item.
- **Before you update is plain text**: no bold, code or links. OxiTide 1.2.0 shows those
  items exactly as written, so `**` and backticks would show there. No HTML comments in a
  notes file either: the parser keeps them as text.
- `make-manifest.mjs --notes-dir docs/release-notes` (the release workflow passes it) puts
  the newest 15 releases' parsed notes in `latest.json` (`changelog`, read by 1.2.0 and
  later) and the tag's notes as plain text in `notes` (shown by older installs). The app
  build bundles every file up to its own version for What's new and Settings → Release notes.
- Preview what the app will get with
  `node -e "import('./scripts/release/notes.mjs').then(m => console.log(JSON.stringify(m.loadEntries('docs/release-notes', 'X.Y.Z', 1), null, 2)))"`.

## Branches (from v1.0.1)

`release/1.x` was cut at `v1.0.1` (V2 spec, V2-D3). V2 work moved off `main` onto `release/2.x`
on 2026-11-28. The rule:

- **`main` stays 1.x until 2.0 is ready for release**, and 1.x takes fixes only: no V2 work
  reaches `main` before then. It is what GitHub shows by default and what installed copies
  were built from.
- **All 2.0 work goes on `release/2.x`** (its integration branches, such as
  `v2/t9-integration`, merge from it), as do new features. It is pushed to both Codeberg and
  GitHub (on GitHub since 2026-11-28), so CI runs on it; the integration branches stay on
  Codeberg.
- **When 2.0 is ready, `release/2.x` becomes `main`** (see the last bullet).

How changes move between them:

- A 1.x fix goes on `release/1.x` (branch from it, or commit there directly). Bump the version
  there and tag `v1.Y.z` on that branch; the release workflow runs on any `v*` tag.
- The workflow enforces this: `scripts/release/check-branch.mjs` fails a `vN.*` tag whose commit
  is not on GitHub's `release/N.x`, so push the branch before the tag; a `v2.*` tag (prereleases
  included) must be on `release/2.x`. A major with no release branch on GitHub (a `v0.0.0-test`
  tag) is not checked.
- **`release/2.x` has its own version**, a numeric prerelease of 2.0.0 (`2.0.0-0` from
  2026-11-28), so a V2 build never reports a 1.x version: the updater compares versions, and a
  V2 build reporting `1.1.11` would be offered `1.1.12`, putting 1.x over a library and session
  V2 has already migrated to refs. `2.0.0-N` sorts above every 1.x and below `2.0.0`. A forward
  merge of a 1.x version bump conflicts on the `version` line of `Cargo.toml` (and the
  `oxitide-*` entries in `Cargo.lock`): keep the 2.x version, then run `cargo check` to settle
  the lockfile.
- **Prerelease suffixes are numeric** (`2.0.0-1`, `2.0.0-2`): the MSI builder rejects anything
  else ("optional pre-release identifier in app version must be numeric-only and cannot be
  greater than 65535 for msi target"), so `-beta.1` or `-rc.1` would fail the Windows build.
- **`main` takes released versions only.** CI's `main-version` job
  (`scripts/release/check-main.mjs`) fails a PR into `main` whose `Cargo.toml` version has a
  suffix, so `release/2.x` cannot be merged into `main` before 2.0 ships. On GitHub, `main`
  takes changes only by PR, and neither it nor the `release/*` branches can be force-pushed
  or deleted (branch protection, admins included). Codeberg's `main` and `release/*` refuse
  force-pushes too.
- The site (`pages.yml`) and the README that GitHub shows deploy from `main`: an edit meant
  to go live before 2.0 belongs on `release/1.x`.
- Then **merge `release/1.x` into `main`** (a PR on GitHub) **and forward into `release/2.x`**,
  never the other way: `release/2.x` carries V2 work that 1.x must not get, so it is merged into
  `main` only when 2.0 ships. Bookkeeping for a 1.x release (its gate note, retro entries) is
  also committed on `release/1.x` and reaches the other branches through those merges.
- A 1.x **feature** release (a minor bump, `1.Y.0`; v1.1.0 was the first), if one is still made
  despite the fixes-only rule, follows the same path:
  the work lands on `release/1.x`, the version is bumped and tagged `v1.Y.0` there, and the
  branch is merged forward. Merge forward early and often while it is in progress (after each
  plan phase), so V2 work on `release/2.x` picks up the new rules (for 1.1, the `t()` rule) before it
  adds more code that breaks them. A feature release also gets release notes
  (`docs/release-notes/v1.Y.0.md`) and a gate note in `plans/notes/` that indexes what is
  open; patch releases on top of it are `v1.Y.z`.
- CI runs on pushes to `release/**`, the same as on `main`.
- 2.0 pre-releases are published as GitHub **prereleases**, which the updater endpoint ignores, so
  1.x installs are never offered them (V2-D3). The workflow marks any suffixed tag
  (`v2.0.0-1`) as a prerelease itself; only a plain `vX.Y.Z` can become Latest.
- **The tag decides the identity** (`scripts/release/identity.mjs`). A final tag (`v2.0.0`) builds
  **OxiTide**, which replaces 1.x and converts its data. A suffixed one (`v2.0.0-4`) builds **OxiTide
  Preview**, which installs beside it (not from a `.deb`: the release's replaces the preview's). The workflow passes the arguments and then checks that the bundles
  have the right name. By hand, for a release-identity build:
  `npm --prefix ui run app:build -- $(node scripts/release/identity.mjs v2.0.0)` (in PowerShell, put the
  printed arguments after `--` yourself). **Do not start such a build on your own data** unless it is meant
  to be converted.
- **Making 2.0 `main`.** Its gate is `plans/notes/2026-12-23-v2.0.0-release.md`. When 2.0 is ready: merge `release/1.x` into `release/2.x` one last time,
  set the version to `2.0.0`, tag `v2.0.0` on `release/2.x` and release as above
  (`check-branch.mjs` requires the tag to be on `release/2.x`). Then merge `release/2.x` into
  `main` by PR (a final `2.0.0` passes `main-version`). From then
  on `main` is 2.x, it follows `release/2.x` the way it followed `release/1.x`, and any later 1.x
  fix still lands on `release/1.x` and merges forward into `release/2.x`, no longer into `main`
  directly. Update this section and `AGENTS.md` (Workflow) in the same PR.

## Notes

- Windows installers are not Authenticode-signed (SmartScreen warns: *More info → Run anyway*);
  verify downloads against `SHA256SUMS.txt`. Updates are still verified against the minisign key.
- The updater runs for Windows installs and for the Linux AppImage. The `.deb` (from 2.0.0) updates through apt, from the
  release's own index; an AUR install through the package manager.
- The AUR recipe is a template (`pkgver=@PKGVER@`, `_tag=@TAG@`); never fill it in by hand. The
  rendered `PKGBUILD` fetches `#tag=vX.Y.Z` from the GitHub `url` (anonymous HTTPS; a Codeberg source
  needs credentials and broke `makepkg`), so the tag must be on GitHub (step 2 pushes it there). A prerelease tag drops its hyphens (`v1.0.0-rc.1` → `pkgver=1.0.0rc.1`)
  so it sorts before the release. The package is `oxitide-zephulbr` (`oxitide` is another player). It is not on the AUR yet; to publish, copy the release's
  `PKGBUILD` into the AUR repo and run `makepkg --printsrcinfo > .SRCINFO`.
- A copy only updates to releases published after it contained the updater, so the first
  updater-enabled version must be installed by hand.
- Local unsigned build (no key needed): `npm --prefix ui run app:build`. Local signed build:
  set `TAURI_SIGNING_PRIVATE_KEY` to the key path and add
  `-- --config crates/oxitide-app/tauri.release.conf.json`.
- **Testing the update flow locally** (spec `2026-12-18-oxitide-update-flow-design.md` §5,
  checklist `plans/notes/2026-12-18-update-flow-smoke.md`): `scripts/smoke/update-server.mjs`
  serves a manifest built from the real notes on `127.0.0.1:8787`. A dev build points at it with
  `OXITIDE_UPDATE_ENDPOINT` and `OXITIDE_UPDATE_AS_VERSION` (both ignored by release builds). For
  a real install between two locally signed release builds, add
  `--config crates/oxitide-app/tauri.smoke.conf.json` (endpoint on `127.0.0.1`, plain HTTP
  allowed) to both builds. **Never publish a build made with the smoke overlay**: it would look
  for updates on the user's own machine. `release.test.mjs` fails if the release workflow
  mentions it.
- To test the pipeline without a real release, push a tag like `v0.0.0-test` on a throwaway branch
  after temporarily setting the `Cargo.toml` version to match, or run the pieces locally:
  `node --test scripts/release/release.test.mjs` and
  `node scripts/release/make-manifest.mjs <bundleDir> <outDir> vX.Y.Z owner/repo --notes-dir docs/release-notes` and
  `node scripts/release/make-pkgbuild.mjs vX.Y.Z <outDir>`.
