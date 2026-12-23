# Smoke helpers

Small tools for the manual smoke checklists in `docs/superpowers/plans/notes/`. None of them
run in CI. They used to live only in the gitignored `.superpowers/`, where nothing would have
kept them.

The PowerShell helpers take `-Identity preview|release` (default: `preview`, what a plain build
of `main` is) and derive every path and name from `scripts/lib/identity.ps1`. `release` is the
owner's daily 1.x data and needs `-ConfirmRelease`; the guard then checks the exe's version
resource and the folder before it touches anything (`docs/agents/perf.md`, the Identity bullet).

| Script | What it does | Used by |
|---|---|---|
| `net-toggle.ps1 -Identity preview\|release` | Run **elevated** and leave it open. It watches `%TEMP%\oxitide-net.cmd` and applies one action per line: `down`/`up` (adapter), `block`/`unblock` (an outbound firewall rule for the app exe only), `status`. A non-elevated shell or agent drives it with `Set-Content $env:TEMP\oxitide-net.cmd down`. The firewall rule name carries the identity's product name. | Network resilience rows (`2026-10-14-network-resilience-smoke.md`, run record `2026-10-24-engine-smokes.md`) |
| `watch-cache.ps1 -Mode new\|spill [-Identity preview\|release]` | Prints cache files as they appear: new `.fmp4` + `.meta` sidecars (download ahead), or `spill-*.part` scratch files appearing and going (seek). Watches the chosen identity's cache. | Same |
| `watch-log.ps1 [-Identity preview\|release]` | Tails the newest app log for network/underrun/error lines, with UTC stamps shown in local time. The file prefix follows the identity. | Same |
| `window-strip.ps1 [-Seconds 10] [-Identity preview\|release]` | Reads an empty strip of the window from the screen and prints the mean and spread of its brightness, twice a second, with whether the window has the focus. It keeps no picture. A spread of 0 in Glass means a flat fill: no material. | Glass (`2026-12-23-v2.1-glass.md`) |
| `glide-probe.mjs <port> <selector> [maxEls]` | Over the WebView2 CDP endpoint: records each matched element's rect every frame while the queue dock opens and closes, and reports how far each frame strays from the glide curve. | Queue dock glide checks (`docs/agents/ui.md`) |
| `glide-steps.mjs <port>` | Lists elements whose height jumps by more than 8 px between two frames of the glide. | Same |
| `update-server.mjs [--version X.Y.Z] [--bundle <dir>] [--port 8787]` | Serves an updater manifest built from the real release notes on `127.0.0.1`. Without `--bundle` a dev build points at it (`OXITIDE_UPDATE_ENDPOINT`, `OXITIDE_UPDATE_AS_VERSION`; debug builds only) to see a real offer; with `--bundle` it also hands out a locally signed build's installers. | Update flow smoke (`2026-12-18-update-flow-smoke.md`) |
| `going-back-root.mjs <dir> [--no-backup\|--bad-backup\|--fresh] [--linux]` | Empties `<dir>` and builds a data root shaped like one OxiTide 2.0 converted: 2.0-shaped files, `migration.json`, a 1.x backup with its manifest (or none, a damaged one, or 2.0's own start), audio cache files and logs. A dev build pointed at it with `OXITIDE_GOING_BACK_ROOT` (debug builds only) shows the going-back window without touching real data. | Going-back smoke, tier A (`2026-12-19-v1.2.1-going-back-smoke.md`) |

The CDP probes need a build with remote debugging on, as the perf harness runs it
(`scripts/perf/run-scenario.ps1` sets `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`). They name no
data path or process identity, so they take no `-Identity`.
