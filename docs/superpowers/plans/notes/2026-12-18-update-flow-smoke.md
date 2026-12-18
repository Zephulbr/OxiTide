# Update flow and release notes — owner smoke

**Status:** Open. Code on `feat/update-flow` (off `release/1.x` at `v1.1.16`), for 1.2.0.

- Spec: `docs/superpowers/specs/2026-12-18-oxitide-update-flow-design.md`; plan
  `docs/superpowers/plans/2026-12-18-update-flow.md`.
- Local gates, 2026-12-18 (Windows, the worktree): `cargo fmt --all -- --check` clean;
  `cargo clippy --workspace --all-targets -- -D warnings` clean; `cargo test --workspace`
  green (oxitide-app 561, oxitide-audio 503 + 5 ignored, oxitide-tidal 286, doc tests);
  `npm --prefix ui run check` 0 errors / 0 warnings; vitest 197 files / 1636 tests green;
  `node --test scripts/release/release.test.mjs` 25 passed; `node scripts/i18n/check.mjs`
  0 errors (210 warnings, the same as `release/1.x`; 52 new messages drafted in all 23
  languages as `machine`, 6 retired); `npm --prefix ui run build` bundles the notes and
  leaves the Developer simulation out. CI's run id goes here once the branch is pushed.

## A. Dev build, no release (`npm --prefix ui run app:dev`)

Settings → System → **Developer** (dev builds only):

- [ ] **Minor update**: the review sheet opens titled "OxiTide ‹newest bundled version›" (no subtitle), the
      newest version open with a New tag, the older one folded to one line; New /
      Improvements / Fixes have centred headings with rules both sides and dot timelines;
      `#54` chip opens the GitHub issue in the browser.
- [ ] The caption badge reads "Update". Later closes the sheet; the badge stays; clicking it
      reopens the sheet.
- [ ] Update now: the footer shows the download line, MB and bar; the badge shows a ring and
      a percentage. Keep listening closes the sheet; the download goes on; a toast says it
      is ready ("Restart") once done, and the badge reads "Restart to update".
- [ ] Cancel during a download returns to Update now, no error.
- [ ] Ready, with music playing: After this track is offered (not when paused); arming it
      shows the toast with Cancel and the badge "After this track"; Don't restart (sheet or
      Settings) undoes it.
- [ ] Restart now (simulated): What's new opens instead of installing, titled "What's new in
      ‹that version›", with All release notes and Got it.
- [ ] **Major update**: the "Before you update:" warning sits above the notes; after Restart
      now the sheet greets "Welcome to OxiTide 2.0".
- [ ] Skip this version: the sheet closes, the badge goes, the toast says it stays in
      Settings → Updates; the Settings row reads "You skipped version …" with Review update.
- [ ] Settings → Release notes: the history sheet lists every bundled release, the installed
      one tagged Installed; All releases on GitHub opens the releases page.
- [ ] Show What's new opens the What's new sheet.
- [ ] No re-render flicker: the sheet and badge stay steady while the download ticks.
- [ ] Hi-Fi Rack: badge, sheet and keys look right; one contrast theme; one translated
      language (e.g. German) fits in the badge and footer buttons.
- [ ] Linux system frame (WSL or bare metal): the badge is a card under Settings in the
      sidebar (an icon on the rail).

## B. The real check against a local manifest (dev build)

```powershell
node scripts/smoke/update-server.mjs                 # offers the newest notes version
$env:OXITIDE_UPDATE_ENDPOINT = "http://127.0.0.1:8787/latest.json"
$env:OXITIDE_UPDATE_AS_VERSION = "1.1.14"            # older than the offer
npm --prefix ui run app:dev
```

- [ ] About 10 s after start: the server logs `GET /latest.json`; the toast "OxiTide … is
      available." with What's new; the sheet lists the versions after 1.1.14 only.
- [ ] Update now fails (no installer is served): the error shows in the footer; the offer
      stays.
- [ ] Skip this version, then restart the dev app: no toast or badge; Settings still offers it.
      Delete `%APPDATA%\OxiTide\config\updates.json` to reset.

## C. A real install, release build to release build (Windows)

Two release builds signed with the updater key, both with the smoke overlay (never publish
these):

```powershell
$env:TAURI_SIGNING_PRIVATE_KEY = "$HOME\.tauri\oxitide.key"
npm --prefix ui run app:build -- --config crates/oxitide-app/tauri.release.conf.json --config crates/oxitide-app/tauri.smoke.conf.json
# install this one (N); then set the workspace version to N+1 locally (do not commit),
# build again the same way into a copy of target/release/bundle, and serve it:
node scripts/smoke/update-server.mjs --version <N+1> --bundle <copy of the N+1 bundle dir>
```

- [ ] Installed N finds N+1; Update now downloads the real installer; Restart now: the
      installer's small progress window, then N+1 opens.
- [ ] N+1 continues the track where it was (playing), and shows "Updated to OxiTide N+1."
      with What's new.
- [ ] Repeat with After this track: the track fades at its end, the app restarts, the next
      track plays from its start.
- [ ] Restart now while paused: N+1 opens paused at the same place.

## D. In the field

- [ ] The first 1.2.x after 1.2.0 (spec UF-D1): a 1.2.0 install shows the review sheet with
      real notes, installs, and shows What's new.
