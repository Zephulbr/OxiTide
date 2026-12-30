# App shell notes

Read before touching `crates/oxitide-app`: efficiency rules, the phone remote, the taskbar toolbar, persisted state files, the output picker, Save for Later/collaborators, own-profile edits, and distribution/updater. Linked from `AGENTS.md`.

- Efficiency rules (Track 13, spec `2026-10-16-oxitide-track13-efficiency-design.md`):
  - the queue is copy-on-write (`Arc<Vec>`) with a revision; `PlaybackState.queue` is not serialized, and the desktop `StateDto` carries it only when `queue_rev` moved (`get_playback_state` always does). The UI keeps its queue when a `state` event omits it. Code that needs the queue on every state must read `queue_rev`, not compare lists.
  - paused is idle: the worker parks on its condvar (no `Position` ticks), releases the output after `PAUSE_RELEASE` (30 s) and reopens the same spec on resume; UI loops (DiscArt, Rack meters/recorder) stop at rest, and the meter emitter goes quiet on silence.
  - output backends push through `oxitide-audio/src/ring.rs` (chunked writes, whole-frame underrun padding); keep per-sample work out of `write`. `stop` drops what is still buffered (~200 ms ring + the device buffer), so a natural end (queue end, a reopen for the next track's format) calls `AudioOutput::drain` first; user skips/seeks/errors stop at once. Underruns are counted per backend (`underruns()`) and tallied by the engine only during playback (`underrun_count`).
  - engine listeners: the engine calls them on the thread that emits, mostly the playback worker between two ring writes. `build_player` therefore registers the app's listeners on `engine_events::Relay`, and never with `engine.subscribe` directly. The relay's one engine listener only queues the event; `oxitide-events` runs the app's listeners in order. It drops what a retired engine (`Engine::is_shut_down`) had queued. A listener that waits (`tray.set_tooltip` waits for the main thread) used to hold the ring's feeder (issue #20). A new app listener goes on the relay too.
  - `webview_idle.rs` sets the WebView2 controller invisible + memory target Low while the main window is minimized or hidden to the tray.
  - while hidden, `position_feed.rs` holds `position` ticks (the newest goes out on show or ahead of any other `playback_event`); the end-of-track sleep timer turns it live (`set_position_feed_live`). A UI feature that needs ticks while hidden must do the same. Windows only (visibility comes from `webview_idle`).
  - the UI's `player.setVolume` coalesces to one call per frame and persists on release (`debounce` for wheel/key steps).
- Phone remote (Track 11, spec `2026-10-09-oxitide-track11-phone-remote-design.md`): `crates/oxitide-app/src/remote/` is an opt-in axum LAN server (`[remote]`, off by default; `AppState::remote` is `None` when off). Peers outside LAN/CGNAT ranges are dropped at accept; `Host` must be the arrival IP or loopback `localhost`; POSTs need JSON + `X-Oxi-Remote: 1`. Phones pair by QR (`#p=<token>`, single-use, 5 min) and get an `HttpOnly` cookie whose SHA-256 is stored in `config\remote.json`. `POST /api/rpc` dispatches through `remote/rpc.rs` — **an allowlist over the existing `commands::*` functions**; a test checks every `generate_handler!` entry is either in `ALLOWLIST` or `NOT_EXPOSED`, so a new command must be classified there. A call's body may be 4 MB (`MAX_RPC_BODY_BYTES`: a play sends up to 5,000 rows with their metadata, issue #137), so `rpc_call` checks the cookie and takes a call slot before it reads one; every other route keeps 64 KB. `GET /api/events` is SSE from `remote/events.rs` (slim `RemoteState`, never the queue; `queueRev` + `get_queue_page`), fed by one engine subscriber that returns at once with no client connected. The phone page is a second Vite entry (`ui/remote.html`, `ui/src/remote/`) that imports `lib/api.ts` **types only** and never `@tauri-apps/*` (guarded by `remote/imports.test.ts`); the server serves exact embedded-asset hits only (Tauri's resolver falls back to `index.html`) and proxies Vite in debug builds. Phone-supplied covers are limited to TIDAL images at the RPC boundary (they reach SMTC/Discord); favorite toggles from any surface go through `AppState::favorite_changed` (desktop `favorite_changed` event + SSE `favorite`); the phone uses Dynamic color via the allowlisted `analyze_cover` and the pure `lib/coverPalette.ts`.
- Taskbar thumbnail toolbar (spec `2026-10-16-oxitide-taskbar-thumbbar-design.md`): `thumbbar.rs` adds Previous / Play-Pause / Next under the Windows taskbar preview via `ITaskbarList3`, re-added on every `TaskbarButtonCreated` (Explorer restarts drop them). Clicks run `tray::run`; state comes from the engine subscriber as a `View` applied on the main thread (COM is apartment-bound). Glyphs are rasterized in Rust per DPI, so there are no icon assets.
- Shell text (spec `2026-11-12-oxitide-v1.1-i18n-a11y-design.md` §10.1): the tray menu and the taskbar tooltips come from `shell_text.rs`, which embeds `ui/src/locales/<code>/shell.json` with `include_str!` (plain strings, English fallback). A new language folder must be added to its `catalogs![...]` list; a test compares the list with the folders. `[ui] language` is `"system"` or a code; the UI resolves `"system"` from the webview's languages and reports the result with `set_shell_language`, which relabels the tray items (kept in `AppState.tray_items`) and re-pushes the taskbar buttons. At startup an explicit saved code labels the tray; `"system"` starts in English until the UI reports. Both `set_language` and `set_shell_language` are sync and `NOT_EXPOSED` to the phone remote.
- Track 10 state (all under `%APPDATA%\OxiTide\config\`): `session.rs` (queue/position/shuffle/repeat restore, `session.json`; logout parks it as `session.parked.json` tagged with the user id, and only that account's next login restores it, while another account's login deletes it), `history.rs` (`history.jsonl` + History/stats), `track_flags.rs` (content-blocking flags, `cache/track_flags.json`), `tray.rs` (tray menu/tooltip/close-to-tray, `ui.close_to_tray`), and `hotkeys.rs` (user-defined global accelerators via `tauri-plugin-global-shortcut`, `[hotkeys]`, empty defaults; once a chord is registered the global handler is the only delivery path). Ids in `session.json` and `history.jsonl` are written as V2 refs (`"tidal:<n>"`, `artist_refs` as `{ ref, name }`) through `stored_ref.rs` and read in either form; IPC payloads keep numbers, so a type that is both persisted and sent to the UI gets a file-only mirror (`history::StoredRecord`).
- `config.toml` (issue #24):
  - **Unreadable files:** `Config::load_reporting` moves a file that does not parse aside and
    runs on defaults. The first copy is `config.toml.bak`; later ones are `config.toml.bak.2`
    to `.bak.9`, so a second failure never replaces the copy holding the user's real settings.
    It returns a `ConfigProblem` (parser reason, line, backup path). `get_config_problem`
    hands that to the UI, which shows an error toast at startup (`lib/configProblem.ts`) with
    an "Open folder" action (`open_config_folder`).
  - **Cache folder:** Settings → Storage sets `cache.dir` through `set_cache_dir`. Users
    should never need to hand-edit the file: a Windows path in a double-quoted TOML string has
    invalid escapes, and that was the reported "reset". The command trims the input, strips
    the quotes from "Copy as path", and wants an absolute folder it can create and write to
    (`oxitide_audio::cache::dir_is_usable`); it fails with the codes `relative` or `unusable`.
    The open `DiskCache` is not swapped: the change applies at the next start.
    `CacheStatusDto.restart_pending` compares the setting with the value the cache was built
    from (`AppState::cache_dir_at_start`).
  - **Folder picker (1.1.15):** Browse… calls `pick_cache_dir` (async, `NOT_EXPOSED`), which
    opens the system folder dialog through `tauri-plugin-dialog` from Rust, parented to the
    window and started at the configured (else current) folder. It returns the folder and
    saves nothing; the UI passes it to `set_cache_dir`, so the same checks apply. The plugin
    is registered for this alone: the capability grants no `dialog:` permission, so the
    webview cannot open dialogs itself. Keep it that way unless a feature needs it.
- Output picker (spec `2026-11-05-oxitide-output-device-picker-design.md`):
  - **`get_output_devices`** (async) returns `OutputDeviceListDto` (`player::device_list_dto`:
    prefs merged, unplugged selected or pinned devices kept, id-drift `moved` pairs) and
    starts one capability-check worker (`device_caps.rs`). The worker emits
    `output_devices_changed` when it finds something, as does the Windows device watcher
    (wired in `main.rs` setup).
  - **Config writers stay sync:** `set_output_device`, `set_device_mode`, `set_device_prefs`,
    `set_device_icons` and `move_device_prefs`.
  - **Learned capabilities** go to `config\device_caps.json`, not `config.toml`. An engine
    subscriber records each bit-perfect exclusive playback without a notice, and config
    writers must stay in command order.
  - **Nicknames never reach diagnostics.**
- Save for Later + Collaborators (spec `2026-10-22-oxitide-save-for-later-collaborators-design.md`):
  - **OxiTide's first writes on the public OpenAPI host.** `post_openapi` / `delete_openapi`
    in `client.rs` send `application/vnd.api+json` and one `Idempotency-Key` per write
    (resends repeat it).
  - **Save for Later:** `later.rs` uses `userCollectionSaveForLaters/me` and hydrates
    pages into the v1 models. The UI singleton `lib/later.svelte.ts` (like `trackFlags`)
    labels the menus. TIDAL stores a saved mix as a `playlists` reference with the mix
    id, so a non-UUID playlist id reads back as `LaterKind::Mix`. Videos are only
    counted.
  - **Invitations:** `shares.rs` creates COLLABORATOR shares and builds
    `tidal.com/playlist/{uuid}/invite?code=…` itself, because TIDAL returns no link.
    `AppState::invites` reuses one per playlist per session.
  - **Members** come from the internal v2 `user-playlists/{uuid}`. TIDAL can't revoke
    grants yet, so there is no "remove collaborator".
  - **Collaborator editing is not built yet.** `Playlist.owned` still means "creator";
    plan Task 1 settles it.
- Own profile (research `plans/notes/2026-11-06-tidal-profiles-research.md`):
  - **Reads and edits** live in `oxitide-tidal/src/profiles.rs`. Edits are `patch_openapi`
    (JSON:API `PATCH`, e.g. `artistBiographies/{id}`).
  - **Picture, banner and logo** use TIDAL's `artworks` flow. `profile_art.rs` shapes the file
    and computes the MD5 the link is signed for (picture: square JPEG ≤ 1280 px; banner: JPEG
    ≤ 2560 px wide, uncropped; logo: PNG, keeps transparency). The client then creates the
    artwork and `put_upload`s the bytes to the pre-signed link TIDAL returns. That link carries
    its own authorization, so no bearer token is sent. Finally it polls until TIDAL has
    processed the file.
  - **UI:** `ProfileEditor.svelte`, `lib/profileEdit.ts`, `lib/ownProfile.ts`.
- Distribution (Track 12, spec `2026-10-13-oxitide-track12-distribution-design.md`, runbook `docs/release.md`): `.github/workflows/ci.yml` runs the Rust and UI gates on Windows + Ubuntu 22.04 (UI build first: `generate_context!` needs `ui/dist`); `release.yml` turns a `vX.Y.Z` tag into a **draft** release via `scripts/release/` (`check-version.mjs`, `make-manifest.mjs`; tests: `node --test scripts/release/release.test.mjs`). The version lives only in the workspace `Cargo.toml` (`[workspace.package]`): `tauri.conf.json` and `ui/package.json` carry none (Tauri falls back to Cargo's), and `check-version.mjs` fails if either gains one. The AUR recipe is a template (`packaging/aur/PKGBUILD.in`) that `make-pkgbuild.mjs` renders from the tag and attaches to the draft release. Updater artifacts come only from the `tauri.release.conf.json` overlay (so local `app:build` needs no key). They are the bare installers and AppImage (`createUpdaterArtifacts: true`), so `tauri-plugin-updater` is built **without** its `zip` feature (no archive extraction, no `zip` crate): never switch the overlay to `"v1Compatible"` (zipped/tarred artifacts) without turning that feature back on, or installed copies cannot apply the update. Self-update lives in `crates/oxitide-app/src/updater.rs` (`tauri-plugin-updater`, called from Rust; thin commands in `commands.rs`, all `NOT_EXPOSED` to the phone remote; `[updates] check_on_start`). Windows shutdown work is `run_exit_work` in `main.rs` — the Windows updater ends the process without `RunEvent::Exit`, so install calls it first. The updater minisign key is not a code-signing certificate; Windows code signing is deferred.
- Update flow (spec `2026-12-18-oxitide-update-flow-design.md`, 1.2.0):
  - **Notes:** `latest.json` carries `changelog`, the parsed notes of the newest 15 releases (`scripts/release/notes.mjs` via `make-manifest.mjs --notes-dir`). `check` reads it from `Update.raw_json` and returns the entries between the installed and the offered version (`changelog_between`, newest first; entries that do not parse are skipped). Rust never parses Markdown. `notes` stays as plain text for builds before 1.2.
  - **Download / install are separate.** `AppState.update` holds the found `Update` and its download (idle, running with a cancel `Notify` and the last progress, or ready with the bytes in memory). `download_update` resolves when the bytes are ready and fails with `cancelled`. `install_update(resume)` takes the ready bytes, writes `config\update_resume.json`, then installs as before. A newer check drops an older download. `get_update_status` lets a page reload pick the badge up again.
  - **State files** (`update_state.rs`): `config\updates.json` holds the skipped version and `notes_seen`. `update_resume.json` is read and deleted once by `take_update_resume`, which the UI calls before restoring the session; it resumes only within 10 minutes and only in the version it was written for. What's new is decided in `main()` **before** the config is loaded (a config file from an earlier run tells an update from a fresh install) and kept in `AppState.whats_new` until `mark_notes_seen`.
  - **Testing:** debug builds honour `OXITIDE_UPDATE_ENDPOINT` (a manifest URL; the plugin allows `http` in debug) and `OXITIDE_UPDATE_AS_VERSION` (check and pick notes as if that version were installed, via `version_comparator`), and then also run the startup check. Release builds ignore both. `scripts/smoke/update-server.mjs` serves such a manifest; `tauri.smoke.conf.json` is the overlay for a local release-to-release install, never for a published build.
- Going back from 2.0 (1.2.1, spec `2026-12-19-oxitide-backups-and-going-back-design.md` BK-D1/BK-D2, plan `2026-12-19-v1.2.1-going-back.md`; `going_back.rs`):
  - **Detection order:** `main()` calls `going_back::at_startup()` right after `init_logging`, before anything reads a config or state file (a test checks the order in `main.rs`). `going-back.json` in the data root means a run that did not finish: it is finished without asking. Otherwise any `migration.json` (2.0's marker; `migrated`, `adopted` or `fresh`, or unreadable) means 2.0 used this data, and the gate runs. Without a marker nothing changes. The gate exists in 1.x only (`CARGO_PKG_VERSION_MAJOR == 1`); a forward merge into `release/2.x` must not make 2.x run it.
  - **The gate** (`run_gate`) is a reduced Tauri app: single-instance, one window labelled `main` on `going-back.html`, and only `get_going_back`, `going_back_apply` (async; it calls `request_restart` on success) and `going_back_quit`. No tray, hotkeys, phone remote, media controls, player or updater, and the config is never read. The configured window is cleared from the context; closing the window quits, like Quit.
  - **The set-aside rule** (`set_aside_plan`): every entry of the config folder and, on Windows, every other entry of the data root moves by rename into `v2-set-aside-<YYYY-MM-DD>[-n]` (built as `.partial`, then renamed), which mirrors the data root. Kept in place: `logs/`, `config.v1-backup-*`, `v2-set-aside-*`, `going-back.*`, audio cache files (`.fmp4`, `.fmp4.meta`, `.part`, `.oxitide-probe-*`) wherever they are, `cache/art`, and links. A folder holding something kept is planned entry by entry. Put back then copies the newest backup that matches its `manifest.json` (size and SHA-256, checked in `detect` and again before copying) into the config folder through `<name>.going-back.tmp`. A backup that does not match is never used; with none, only Start fresh is offered.
  - **The journal** `going-back.json` is written before the first move and after each step (`moved`, `copied`, the stage). A crash re-runs to the same result (a test stops after every step); an error keeps the journal, so Retry, or the next start, continues. Nothing is deleted.
  - **Plan P-4:** the last step stores the marker's `app_version` as `skipped` in `config\updates.json` (and, for Start fresh, `notes_seen`, so no What's new), so 1.x does not offer 2.0 again by itself; Settings → Updates still does. The keyring is not touched.
  - **Testing:** debug builds honour `OXITIDE_GOING_BACK_ROOT`, a scratch data root shaped like a converted one (`config\` inside it on Windows); release builds ignore it.
