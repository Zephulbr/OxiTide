# AGENTS.md

Unofficial TIDAL desktop client (Tauri 2 + Rust + Svelte 5), personal use. 1.x is the TIDAL client; 2.0 (on `release/2.x`, see Workflow) turns it into a player with sources: TIDAL plus local files on internal and removable drives, fully usable with no TIDAL account. Windows comes first; Linux is labelled "work in progress" for 1.0 (bare-metal checks closed 2026-11-10, known issues in the v1 release gate §6). CI (GitHub Actions) runs the Rust/UI gates; smoke checks, the perf harness, and releases' final sign-off stay manual.

- 2.0: the design is `docs/superpowers/specs/2026-10-17-oxitide-v2-modular-sources-design.md` (decisions cited as `V2-Dn`); its plans are `docs/superpowers/plans/2026-11-12-v2-m0-m1-foundations.md` onward, one per milestone (tasks cited as `Tn`).
- 1.x: track status and sequencing are in `docs/superpowers/specs/2026-09-24-oxitide-post-mvp-roadmap.md`.
- Completion and smoke notes for both are in `docs/superpowers/plans/notes/`.

## Commands

Prereqs: Rust 1.99.1 (`rust-toolchain.toml` pins the exact version, with clippy/rustfmt; CI reads it from there; bump it deliberately in its own commit; run `rustup install` in the repo after a bump, since rustup's implicit auto-install is deprecated), Node `^22.22.2 || ^24.15 || >=26` (jsdom 30's range; Node 20 breaks the UI tests; CI uses 24), and a one-time `npm --prefix ui install` (also installs the Tauri CLI locally).

- Dev run: `npm --prefix ui run app:dev` (starts Vite on port 1420, then the Tauri window).
  - `cargo run -p oxitide-app` is a trap: the debug build loads `devUrl` (http://localhost:1420) and fails with "localhost refused to connect" unless Vite is already running.
- Package installer: `npm --prefix ui run app:build` (NSIS per-user + MSI; artifacts under `target/release/bundle/`). Unsigned; WebView2 downloads at install time.
- Rust: `cargo fmt --all` (CI runs `cargo fmt --all -- --check`, rustfmt defaults, no `rustfmt.toml`); `cargo test --workspace`; `cargo clippy --workspace --all-targets -- -D warnings`. Single test: `cargo test -p oxitide-tidal <test_name>`.
  - Identity: a plain build is **OxiTide Preview**; `cargo build -p oxitide-app --features release-identity` (Tauri builds add `--config crates/oxitide-app/tauri.identity-release.conf.json`) is the release **OxiTide** (see `docs/agents/app-shell.md`, "Preview identity"). `build.rs` refuses a release build with only one of the two; in CI the tag decides (`scripts/release/identity.mjs`).
  - CI runs the tests with `cargo nextest run --workspace --profile ci` (`.config/nextest.toml`: up to two retries) plus `cargo test --workspace --doc`. A test that passes only on a retry shows as a "Flaky test" warning on the run: treat it as a bug to fix, not noise.
  - Dependency advisories: `cargo audit` (accepted ones in `.cargo/audit.toml`, each with its reason) and `npm --prefix ui audit --omit=dev`; the Audit workflow runs both weekly and on lockfile changes.
- UI: `npm --prefix ui run check` (svelte-check); `npm --prefix ui test` (vitest). Single test: `npm --prefix ui test -- src/lib/format.test.ts`.
- Linux (WSL2 Ubuntu 22.04): environment, apt prerequisites, and build/package commands live in `docs/linux-build.md`; run the same `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` gates there — they compile the `cfg(target_os = "linux")` code.

## Topic guides

Read the guide for the area you touch before changing it:

- `docs/agents/audio.md` — `crates/oxitide-audio`: queue commands (shuffle, add, previous), network resilience and offline cache, feeding the device on time (issue #20), WASAPI exclusive/ASIO/ALSA output and device fallback, DSP/crossfade/AutoMix and its stored measures, autoplay, volume, local file playback, casting hand-offs.
- `docs/agents/app-shell.md` — `crates/oxitide-app`:
  - 1.x: efficiency rules (queue rev, paused idle, output ring/drain, the engine-event relay), phone remote, taskbar toolbar, shell text, persisted state files (session/history/flags/tray/hotkeys), `config.toml` recovery and cache folder, output picker, Save for Later + collaborators, own-profile edits/uploads, the preview field log (`field_log.rs`, `scripts/field/report.mjs`), distribution/updater.
  - 2.0: the source registry and router, player lifetime, the Local library (scan host, artwork, track files, tag writes and the tag editor, tag health, mixes, analysis, integrations), `library.db` and its backups, OxiTide playlists, M3U8, the system clock, TIDAL Connect, the preview identity, the release first run, coming back from 1.x.
- `docs/agents/ui.md` — `ui/`:
  - 1.x: styling, tokens and modes, Hi-Fi Rack, Home/Explore, page data cache, name links, queue dock glide, window chrome, drag and drop, the sidebar collection, translations and accessibility, CatJam (beat tracking, output lead).
  - 2.0: the search scope, shared rows, Local pages and the source chip, the source gate and onboarding, Settings → Sources and backups, OxiTide playlists, M3U8, the tag editor and tag health, local analysis, the combined Home and mixes, clock times, casting.
- `docs/agents/perf.md` — the `scripts/perf/` harness, scenarios (including S16 local analysis and S18 casting) and budgets.

## Architecture

- `crates/oxitide-core` — the source-neutral types every other crate shares (V2-D19, V2-D24, V2-D25): refs (`TrackRef`, `AlbumRef`, `ArtistRef`, `PlaylistRef`, `ArtRef`; `<source>:<id>` on every shared surface), `Quality`/`AudioFormat`, `ReplayGain`, `SourceError`, `StreamPlan`, summaries, and the source vocabulary (`Source`, `Playback`, `Library`, `Search`, `SourceState`, `Capabilities`). No I/O, no async runtime, `forbid(unsafe_code)`.
- `crates/oxitide-tidal` — pure async TIDAL API client (PKCE auth, token refresh, catalog/search/library/home) plus TIDAL's manifest parsing. It depends on `oxitide-core` only; no Tauri/UI deps.
  - `source` turns a DASH or BTS `playbackinfo` body into a core `StreamPlan` (`mpd.rs` is its DASH parser). Errors convert to `oxitide_core::SourceError` (the message is the full user-visible text, `tidal error: …`).
  - All HTTP goes through `TidalClient` in `client.rs`; new endpoints should reuse it. Reads go through `get` / `get_all_pages` (and the `get_v2` / `get_openapi` bases), writes through its `post_*` / `put_*` / `patch_openapi` / `delete_*` helpers. It does single-flight refresh-on-401 and retries GETs up to 3 times on transport failures and 502–504 (writes retry only when the connection never opened). The one unauthenticated call is `put_upload` to a pre-signed artwork link.
  - Build the `reqwest::Client` with `oxitide_tidal::http_client()` (timeouts, 30 s idle-pool retirement, TCP keepalive — idle keep-alive sockets go stale during long tracks), or `oxitide_tidal::build_client` for other settings.
  - Clients trust the bundled Mozilla roots plus the OS certificate store (HTTPS-scanning antivirus, corporate proxies); `build_client` falls back to the bundled roots alone when the OS store is unreadable. A TLS failure is `Error::Tls`: a GET gets one quick retry (`TLS_GET_ATTEMPTS`; the interference it meets can be intermittent), a write none; still `is_transient` for the offline paths.
- `crates/oxitide-local` — the Local source (V2 spec §4.1): library folders on internal and removable drives, content-derived track ids, the rebuildable SQLite index (`local.db`), tags, artwork, analysis and mixes. Only `oxitide-app` may depend on it, and it never depends on `oxitide-audio` or `oxitide-tidal` (V2-D24). `tag_write/` is the only code that changes a file in a library folder; read its module docs before touching it.
- `crates/oxitide-connect` — the device side of TIDAL Connect casting (spec `2026-11-25-oxitide-tidal-connect-design.md`): mDNS discovery, the TLS verifier whose only anchors are TIDAL's two Connect CAs (never the OS store or Mozilla roots, no `ws://`), and the WebSocket session. No keyring and no HTTP: the cloud queue is `oxitide-tidal`'s `connect_queue.rs`, and the caller passes the access token in. Logs and errors never carry tokens, the user id, session or queue ids, or a device address (a device's TXT `id` only hashed). Any log filter must keep `tungstenite` at `info` or above: at trace it logs whole frames, token included.
- `crates/oxitide-audio` holds the engine (queue, decode, cache, output) over `oxitide-core`'s source-neutral stream types (`Quality`, `ReplayGain`, `StreamPlan`, `SourceError`); it does not depend on `oxitide-tidal`. `crates/oxitide-app/src/player.rs` wires it and maps DTOs.
- `crates/oxitide-app` — Tauri shell; the only crate that sees every source.
  - Sources: `src/sources/` holds the `SourceRegistry` (`AppState::sources`, in `[sources]` order) and the `Router`, the one `Playback` the engine gets, which dispatches by the ref's source key. `TidalSource` and `LocalSource` live beside them (`docs/agents/app-shell.md`, "Sources").
  - Commands: new `#[tauri::command]` fns in `src/commands.rs` must also be listed in `generate_handler![...]` in `src/main.rs`, or the UI's `invoke` fails. Every new command must also be classified in the phone remote's `ALLOWLIST` or `NOT_EXPOSED` (`remote/rpc.rs`; a test checks it).
  - Command threads: a plain `#[tauri::command] pub fn` runs on the main thread; a test fails unless it is listed in `SYNC_COMMANDS` (commands.rs tests) with its reason. Transport/queue commands and config writers stay sync (arrival order; settings read-modify-write the whole config). Work that does not depend on call order goes in `#[tauri::command(async)]`, which takes it off the main thread but runs it on an async runtime worker (tauri-macros spawns the sync body as a future); anything that can block for long (disk or volume queries, SQLite, decoding) also goes through `tauri::async_runtime::spawn_blocking` or a thread of its own, so it never holds a runtime worker.
  - Player lifetime (V2 M4 T24; details in `docs/agents/app-shell.md`, "Player lifetime"): the engine is built once at startup and never replaced, and things still drop inside async commands (a TIDAL session on every sign-in), so anything they own must be droppable there. `AppState` clears or replaces what it holds and drops the old value **after** releasing the lock; a panic under it poisons every later command (`plans/notes/2026-10-28-linux-home-lag.md`).
- `ui/` — Svelte 5 runes only (`$state`, `$props`, `$effect`); no Svelte 4 stores or `export let`. Routing is a hand-rolled `Route` union in `ui/src/lib/nav.svelte.ts`, switched in `App.svelte`.
- App icon: SVG sources in `crates/oxitide-app/icons/svg/` (size-specific variants of one mark; `ui/public/favicon.svg` is a copy of `icon-64.svg`). Never hand-edit the PNG/ICO files in `icons/` — run `node scripts/icons/build-icons.mjs` to regenerate them. It also writes `icons/preview/` (the same mark with ring and wave colours swapped), which the preview identity's `tauri.conf.json` lists; the release overlay lists `icons/`.

## Rules that apply everywhere

Details are in the topic guides; these bite in any task:

- User-visible text goes through `t()` (`ui/src/lib/i18n.svelte.ts`): a key in `ui/src/locales/en/<ns>.json` (ICU MessageFormat) with a translator note in `locales/notes/`. Whole sentences with placeholders, never concatenated translated fragments; `Intl` calls take `i18n.locale`. Tray and taskbar text is `shell.json` (`shell_text.rs`). `node scripts/i18n/check.mjs` gates the catalogs. Extraction of older text is in progress (v1.1 plan); any text you touch moves to `t()`.
- Components consume **semantic tokens only** (`--surface-*`, `--text`, `--accent`, …), never base or `--dyn-*` values, and must not branch on mode (flags live on `appearance`). Icons are inlined Lucide paths — no unicode glyphs. Update `ui/design/DESIGN.md` / `ui/design/<mode>/DESIGN.md` with any visual change.
- Pages that load through `lib/viewCache.ts` must call their load inside `untrack` in the mount effect (else `effect_update_depth_exceeded`), and writes must invalidate what they change.
- Width-driven layout must be CSS (container/media queries), not a JS width count (it breaks the queue dock glide).
- Never use HTML5 DnD; all drag and drop goes through `lib/dragDrop.svelte.ts`.
- New `QueueItem` literals in Rust need `artist_refs` + `album_id`, and every id be a ref: `TrackRef::tidal(id)`, `AlbumRef::tidal(id)`, `ArtistLink { artist: ArtistRef::tidal(id), name }`, `ArtRef::from_legacy_str(cover)`.
- Code that needs the queue on every state reads `queue_rev`; `state` events omit an unchanged queue.
- DSP identity settings must stay a no-op (exclusive `i32` output is sample-exact); a stage that alters samples clears `PlaybackState.bit_perfect` and lists itself in `dsp_stages`.
- Never fetch tempo or beat data, and never send track ids anywhere for it; beats come only from local analysis.
- The version lives only in the workspace `Cargo.toml`; `tauri.conf.json` and `ui/package.json` must not gain one.

## IPC contract

- `invoke` sends camelCase args; Rust params stay snake_case (`redirect_url` ↔ `redirectUrl`).
- Payload field names are inconsistent and driven by serde attributes (`Track.audioQuality` is renamed, `HomeItem.item_type` is verbatim). Rust DTOs are the source of truth — keep `ui/src/lib/api.ts` interfaces in sync by hand.
- The phone remote's RPC mirrors `invoke`: `{method, params}` with camelCase params mapped onto snake_case in `remote/rpc.rs`; errors are `"<code>: <message>"`. Its wire types (`RemoteState`, `RemoteQueuePage`, …) are camelCase and mirrored in `api.ts` like any DTO.
- Auth is PKCE with a browser + paste-back redirect (no embedded webview); `auth_restore` silently refreshes on startup.

## Testing / security quirks

- HTTP tests use `wiremock` and must never hit the live TIDAL API.
- Tokens live in Windows Credential Manager via `KeyringStore` (service `oxitide` in the release identity, `oxitide-preview` in preview builds; user `tidal`); unit tests must use `MemoryStore`. Never log token values (`TokenSet` has a redacting `Debug` impl). On Linux the backend is the Secret Service (a session-only fallback when none is running); note that keyring v3 silently falls back to its mock store if no platform feature is enabled.
- GUI smoke checks require a human, a real account, and a browser login; record them as checklists in `docs/superpowers/plans/notes/`. Reusable smoke helpers (network toggle, cache and log watchers) live in `scripts/smoke/`.
- Component tests are jsdom per file (`// @vitest-environment jsdom`) via `@testing-library/svelte`; pure-logic tests stay on node. Modal focus handling lives in `lib/focusTrap.ts`, `lib/portal.ts` and `lib/dialogs.svelte.ts`; route titles in `lib/titles.ts` (with the skip link in `App.svelte`).

## Workflow

- Branches: `main` stays 1.x until 2.0 is ready for release, and 1.x takes fixes only. All 2.0 work goes on `release/2.x` (from `v1.0.1`; its integration branches, such as `v2/t9-integration`, merge from it). A 1.x fix goes on `release/1.x`, is released (tagged `v1.Y.z`) from there, and `release/1.x` is then merged into `main` (by PR) and forward into `release/2.x`. Never merge `release/2.x` into `release/1.x` or `main`. The one exception is when 2.0 is ready: it is tagged on `release/2.x` and then merged into `main`, which becomes 2.x (`docs/release.md`, "Branches"). `release/2.x` carries its own numeric prerelease version (`2.0.0-N`; MSI rejects `-beta`/`-rc`), never a 1.x one: on a forward merge's `Cargo.toml` conflict keep the 2.x version. CI fails a PR into `main` with a prerelease version (`scripts/release/check-main.mjs`).
- Once `v2.0.0` is published, **never mark a 1.x release "Latest" on GitHub**: the 2.0 `.deb`'s apt source and the app's updater both read `releases/latest/`, so it would break updates for every 2.0 install (`docs/release.md`, "A 1.x release is never Latest").
- Feature work is spec'd/planned as dated files in `docs/superpowers/specs/` and `docs/superpowers/plans/`; extend that series instead of inventing new structure. `.superpowers/` is gitignored brainstorm/session state: nothing a doc or a later run depends on may live only there.
- Notes in `plans/notes/` carry their status in a `**Status:**` line at the top; the `DONE-` filename prefix is historical (pre-2026-10-08 notes) and is not used for new ones. A release's gate note indexes what is open.
- Sign-offs: the owner may pass a smoke as a whole, but the tick says what was exercised in one line. An item whose evidence is a machine record (a perf corpus, a CI or release run) is ticked only with that record's id (and for a corpus, `check.mjs`'s exit code); "marked done" without it is not evidence.
- Legal/security surface: root `LICENSE` (AGPL-3.0-or-later) and `THIRD_PARTY_NOTICES.md`; the webview CSP lives in `crates/oxitide-app/tauri.conf.json` (`csp` + `devCsp`) — update the allowlist when adding a remote origin.
