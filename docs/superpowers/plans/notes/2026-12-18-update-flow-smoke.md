# Update flow and release notes — owner smoke

**Status:** A–C passed by the owner, 2026-12-18 (Windows). D stays open until a 1.2.x after
1.2.0 reaches a 1.2.0 install. Code on `feat/update-flow` (off `release/1.x` at `v1.1.16`), for
1.2.0.

- Spec: `docs/superpowers/specs/2026-12-18-oxitide-update-flow-design.md`; plan
  `docs/superpowers/plans/2026-12-18-update-flow.md`.
- Local gates, 2026-12-18 (Windows, the worktree): `cargo fmt --all -- --check` clean;
  `cargo clippy --workspace --all-targets -- -D warnings` clean; `cargo test --workspace`
  green (oxitide-app 561, oxitide-audio 503 + 5 ignored, oxitide-tidal 286, doc tests);
  `npm --prefix ui run check` 0 errors / 0 warnings; vitest 197 files / 1636 tests green;
  `node --test scripts/release/release.test.mjs` 25 passed; `node scripts/i18n/check.mjs`
  0 errors (210 warnings, the same as `release/1.x`; 52 new messages drafted in all 23
  languages as `machine`, 6 retired); `npm --prefix ui run build` bundles the notes and
  leaves the Developer simulation out.
- CI on PR #61 (head `9fcea6d0`): run 50280226918, green (Windows, Linux, Node scripts;
  "Main takes released versions" skipped, as on any PR into `release/1.x`).

## A. Dev build, no release (`npm --prefix ui run app:dev`)

Settings → System → **Developer** (dev builds only):

- [x] **Minor update**: the review sheet opens titled "OxiTide ‹newest bundled version›" (no subtitle), the
      newest version open with a New tag, the older one folded to one line; New /
      Improvements / Fixes have centred headings with rules both sides and dot timelines;
      `#54` chip opens the GitHub issue in the browser.
- [x] The caption badge reads "Update". Later closes the sheet; the badge stays; clicking it
      reopens the sheet.
- [x] Update now: the footer shows the download line, MB and bar; the badge shows a ring and
      a percentage. Keep listening closes the sheet; the download goes on; a toast says it
      is ready ("Restart") once done, and the badge reads "Restart to update".
- [x] Cancel during a download returns to Update now, no error.
- [x] Ready, with music playing: After this track is offered (not when paused); arming it
      shows the toast with Cancel and the badge "After this track"; Don't restart (sheet or
      Settings) undoes it.
- [x] Restart now (simulated): What's new opens instead of installing, titled "What's new in
      ‹that version›", with All release notes and Got it.
- [x] **Major update**: the "Before you update:" warning sits above the notes; after Restart
      now the sheet greets "Welcome to OxiTide 2.0".
- [x] Skip this version: the sheet closes, the badge goes, the toast says it stays in
      Settings → Updates; the Settings row reads "You skipped version …" with Review update.
- [x] Settings → Release notes: the history sheet lists every bundled release, the installed
      one tagged Installed; All releases on GitHub opens the releases page.
- [x] Show What's new opens the What's new sheet.
- [x] No re-render flicker: the sheet and badge stay steady while the download ticks.
- [x] Hi-Fi Rack: badge, sheet and keys look right; one contrast theme; one translated
      language (e.g. German) fits in the badge and footer buttons.
- [x] Linux system frame (WSL or bare metal): the badge is a card under Settings in the
      sidebar (an icon on the rail).

## B. The real check against a local manifest (dev build)

```powershell
node scripts/smoke/update-server.mjs                 # offers the newest notes version
$env:OXITIDE_UPDATE_ENDPOINT = "http://127.0.0.1:8787/latest.json"
$env:OXITIDE_UPDATE_AS_VERSION = "1.1.14"            # older than the offer
npm --prefix ui run app:dev
```

- [x] About 10 s after start: the server logs `GET /latest.json`; the toast "OxiTide … is
      available." with What's new; the sheet lists the versions after 1.1.14 only.
- [x] Update now fails (no installer is served): the error shows in the footer; the offer
      stays.
- [x] Skip this version, then restart the dev app: no toast or badge; Settings still offers it.
      Delete `%APPDATA%\OxiTide\config\updates.json` to reset.

Evidence (server log, 2026-12-18, offer 1.2.0): 19:20:23 `GET /latest.json` 10 s after start,
the app logged `update available version=1.2.0`; 19:22:00 `GET /files/none` (Update now, failed);
19:24:11 after the restart the app logged `update available (skipped) version=1.2.0`.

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

- [x] Installed N finds N+1; Update now downloads the real installer; Restart now: the
      installer's small progress window, then N+1 opens.
- [x] N+1 continues the track where it was (playing), and shows "Updated to OxiTide N+1."
      with What's new.
- [x] Repeat with After this track: the track fades at its end, the app restarts, the next
      track plays from its start.
- [x] Restart now while paused: N+1 opens paused at the same place.

Evidence (2026-12-18): N = 1.1.16, N+1 = 1.2.0, both signed and built with the smoke overlay.
The key's empty password cannot be set as an env var from Windows PowerShell, so a Node wrapper
spawned `tauri build` with `TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""`. The N+1 installer was
downloaded once per run: 19:44:40 (C1–C2), 19:48:10 (C3), 19:51:51 (C4). Afterwards the real
v1.1.16 NSIS installer was reinstalled (SHA-256 matches `SHA256SUMS.txt`) and the test builds'
`updates.json` was removed.

## D. In the field

- [ ] The first 1.2.x after 1.2.0 (spec UF-D1): a 1.2.0 install shows the review sheet with
      real notes, installs, and shows What's new.
