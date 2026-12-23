# V2 M0 + M1 foundations (plan)

- **Date:** 2026-11-12
- **Status:** In progress. Landed: T1 (`27e400e`), T2 (`79443c1`), T3 (`79763d1`), T4
  (`d5842a6`), T5 (`0280a24`), T6 (`3d2e999`), T7 (`ede55b2`), T8 (`3dab89e`), and together
  T9a (`3e3db41`), T9b (`a70aaef`), T10 (`f8d0df9`), T12 (`9c5d1a2`), T18 (`bf0c09b`). Running:
  T17. Not started: T11 (waits for the owner: real 1.x files or writer-derived samples).
- **Owner checks open:** the preview has never been launched (first start, the 1.x import and
  its `import.json`, paste-back sign-in), and since T9/T10 the UI and the backend speak a new
  wire format that only the app itself can prove end to end (play, queue, history, lyrics,
  favorites, the phone remote); T4's Linux code and T9b's `media_controls_linux.rs` edits have
  only been compiled or not compiled at all.
- **Integration checkout:** the primary checkout has been on `release/1.x` since 2026-11-12
  21:51 (the owner's), so `main` is advanced from the worktree `.worktrees/t9` (branch
  `v2/t9-integration`, kept equal to `main`) by fast-forward. A delegated task must check that
  its worktree is based on `main` before it starts.
- **Perf and smoke scripts** take `-Identity preview|release` since T18 (default preview) and
  refuse a mismatched executable; the release folder needs `-ConfirmRelease`. Not yet run
  against a real build: the owner's checklist is in T18's report (`docs/agents/perf.md` has
  the commands). Still on the 1.x path: `scripts/audio/level-probe.mjs` (Linux).
- **V2-D32 gate:** met by T3. A `lofty` tag-only rewrite leaves the audio key unchanged for FLAC
  (with and without STREAMINFO MD5), MP3, M4A (AAC, ALAC), WAV, AIFF and Ogg Vorbis, including
  trailing ID3v1 / APE tags on MP3; the demuxer never hands out the Xing/LAME frame or the Ogg
  header packets (`crates/oxitide-local/tests/audio_key.rs`).
- **Spec:** `specs/2026-10-17-oxitide-v2-modular-sources-design.md` (decisions `V2-D…`).
- **Covers:** M0 (preview identity), M1 (`oxitide-core`, refs through the engine and saved data)
  and the parts of M3 that depend on nothing else (audio keys, volume identity). M2 and the rest
  of M3 get their own plans.

## How this plan is run

The owner asked (2026-11-12) for V2 to be built by delegated agents: an orchestrator splits the
work, hands each task to a DeepSeek V4.1 Flash agent in its own worktree, reviews the result and
either sends it back with findings or lands it on `main`. Nothing reaches `main` unreviewed.
On 2026-11-14 the OpenCode Go weekly limit stopped the DeepSeek agents; the owner chose that the
orchestrator does small tasks and review fixes itself and delegates the rest to Claude Haiku 5.5.
Each commit message names who implemented it.

- One task = one worktree = one branch. Tasks in the same wave touch disjoint files.
- The agent commits on its own branch (local commits, never pushed). The orchestrator reviews
  `main...<branch>`, re-runs the gates, and squash-merges.
- A wave starts from the `main` that holds every earlier wave.

## Rules for every delegated task

1. Read `AGENTS.md`, the topic guide for the area you touch (`docs/agents/*.md`), your task
   section below, and the spec decisions it names. The spec wins over this plan where they differ;
   report the difference.
2. **Stay inside your task's file scope.** If the task cannot be done without touching another
   file, stop and report why. Do not fix unrelated things you notice; list them in the report.
3. Add no dependency that your task section does not name. If you need one, report it with the
   reason, the licence and the alternatives.
4. Tests never touch the network, the real app data folders (`%APPDATA%\OxiTide*`,
   `~/.config/oxitide*`), the registry or the keyring. Use temp directories and in-memory stores.
5. Do not run the app (`app:dev`, `tauri dev`, an installer). Do not push. Do not switch branches
   or touch `main`. Commit on the branch your worktree is on, with messages in the repository's
   style (`feat(core): typed refs`, `test(local): …`).
6. Comments say why, not what. No comments that narrate the change ("added for V2"), no emoji, no
   unicode glyph icons. Match the style of the surrounding code.
7. Every claim in your report is checked. Run each gate your task lists and quote its last lines.
   A gate you could not run is reported as not run, with the reason.
8. **Report format** (your final message): what you built (files); decisions you made that the
   task left open; anything that differs from the task or the spec; gate results; open questions.

## Waves

| Wave | Task | Scope | Needs |
|---|---|---|---|
| 1 | T1 `oxitide-core` types | `crates/oxitide-core/` | — |
| 1 | T2 preview identity + 1.x import (M0) | `crates/oxitide-app/`, `crates/oxitide-tidal/src/token_store.rs` | — |
| 1 | T3 audio key + fixtures | `crates/oxitide-local/src/audio_key.rs`, its tests and fixtures, `scripts/fixtures/` | — |
| 1 | T4 volume identity + library roots | `crates/oxitide-local/src/volume/` | — |
| 1 | T5 UI ref helpers | `ui/src/lib/refs.ts`, `ui/src/lib/artwork.ts` + tests | — |
| 2 | T6 engine off `oxitide-tidal` | `oxitide-audio` uses core's `Quality` / `ReplayGain` / `StreamPlan` / `SourceError`; manifest parsing moves to `oxitide-tidal::source` | T1 |
| 2 | T7 tag reading + grouping keys | `crates/oxitide-local/src/tags/` | T1, T3 |
| 2 | T8 `local.db`: SQLite helpers, schema, write path | `crates/oxitide-local/src/db/`, `src/index/` | T1, T3, T4, T7 |
| 3 | T12 the scanner | `crates/oxitide-local/src/scan/` | T3, T4, T7, T8 |
| 3 | T9a refs through the engine and the app boundary | `QueueItem` ids become refs; `stored_ref` replaced by core's serde | T6 |
| 3 | T9b refs through the app's shared surfaces and saved files | history, flags, lyrics, remote, media controls | T9a |
| 3 | T10 refs through the UI | `api.ts` and every consumer | T5, the contract in "T9a / T9b / T10" |
| 4 | T11 saved data: legacy read table | one fixture per V2-D34 row | T9b |

Waves 2–4 are an outline; each task's section is written when its wave starts. T9a, T9b and T10
land on `main` together (the UI is broken at runtime in between).

Tests seen failing once under load while other worktrees were compiling, in code no task had
touched (the wall-clock class of `plans/notes/2026-11-11-v1-retro.md`): engine
`skip_on_the_open_device_fades_out_the_old_track`,
`he_aac_cache_hit_and_offline_sidecar_replay_without_fetching`,
`he_aac_seek_uses_output_frames_for_network_and_cached_sources`,
`he_aac_network_plays_all_signaling_variants_at_the_output_rate`; app
`perf::tests::cycle_time_converts_to_real_milliseconds` (its lower bound assumes the thread is
not preempted). They belong to the test-clock item below. The first of them also fails on an
idle machine about once in ten isolated runs (1 of 8 on 2026-11-12, after T9a; it failed the
same way before T9a).

Left open by T9 / T10, for M2 and M4 (none is reachable until a second source exists):
`get_stats` top tracks carry no duration, so History Stats cannot queue one from another source;
the phone can queue such a row but has no source-neutral play command; `get_track_flags` stays
TIDAL-only, so another source's tracks are never content-filtered; a favorite on another source
has no write path until the generic `set_favorite`. UI-owned saved shapes outside V2-D34 that
T10 keeps readable: `oxitide.nav` route history with numeric ids, and the sort-memory keys
(`album:<n>`, `artist:<n>`), which keep their text.

Left open by T12 and T18:
- a file whose tags `lofty` cannot read and whose audio is truncated is listed with an empty
  `meta` key, so two such files share one track; a lenient tag read in `tags` would give V2-D32
  its real fields;
- removals are one transaction per location (the write path has no `remove_locations` burst);
- file symlinks are skipped as well as directory links, and a hidden file's location is
  removed on the next complete scan;
- ~~the identity guard cannot see a build with the `release-identity` feature but without the
  Tauri overlay; making `build.rs` refuse that pairing would close it.~~ Closed 2026-12-23
  (`build_identity.rs`).

Disk: every delegated worktree that builds the app holds about 14 GB under `target/`. The
volume filled on 2026-11-12; the build caches of finished tasks are deleted after their merge.

Not scheduled here, to place later: the engine test clock (`plans/notes/2026-11-11-v1-retro.md`,
"Open"), the V2 release gate note, the V2-D42 perf fixture library, the perf and smoke scripts'
data root (they must follow the build's identity), the preview's name in the UI's own strings
(`ui/src/lib/titles.ts` and others still say "OxiTide"), the library queries on top of T8 (they
wait for M2's summary types), a user-picked primary location (T8 picks the lowest path), and a
`THIRD_PARTY_NOTICES.md` refresh before the first preview build (T3 added `xxhash-rust`,
BSL-1.0, and the symphonia MP3 / ALAC crates, MPL-2.0; T7 `lofty`, MIT OR Apache-2.0, and
`unicode-normalization`, (MIT OR Apache-2.0) AND Unicode-3.0; T8 `rusqlite` / `libsqlite3-sys`,
MIT, with bundled SQLite, public domain).

---

## T1 — `oxitide-core` types

**Scope:** `crates/oxitide-core/` only (the crate skeleton exists). Additive: nothing else in the
workspace uses the crate yet, so no other crate changes. Dependencies: `serde`, `thiserror`
(`serde_json` for tests). Spec: V2-D19, V2-D24, V2-D25 (`SourceError`), V2-D34.

### Modules

**`refs`** — typed refs over one string form `<source>:<id>`.

```rust
pub struct Ref<K: RefKind> { raw: Arc<str>, colon: u16, _kind: PhantomData<fn() -> K> }
pub type TrackRef = Ref<kind::Track>;     // also AlbumRef, ArtistRef, PlaylistRef, ArtRef
```

- Kinds are zero-sized marker types in `refs::kind`; mixing kinds is a compile error.
- `Ref::new(source, id) -> Result<Self, RefError>`; `Ref::parse(&str)` and `FromStr` (strict:
  the canonical form only); `source()`, `id()`, `as_str()`, `is_source(&str)`.
- Source keys match `[a-z][a-z0-9-]{0,31}` (hand-written check, no `regex` crate). `http` and
  `https` are never valid source keys (they would be ambiguous with legacy URLs). `url` and
  `oxitide` are valid in a ref but reserved: expose `is_reserved_source(&str)` for the registry.
- The id is everything after the **first** colon, is non-empty and may contain colons.
- `tidal(id: u64)` constructors on Track / Album / Artist; `tidal_id() -> Option<u64>` on the
  same kinds (`Some` only for a `tidal` source with a numeric id).
- `Clone` (refcount bump), `PartialEq`/`Eq`/`Hash`/`Ord` (by string), `Display` (the string),
  `Debug` (kind + string, e.g. `TrackRef("tidal:1")`), `Send + Sync`.
- **Serialize:** always the canonical string.
- **Deserialize:** tolerant of the 1.x shapes (V2-D34), per kind, through
  `Ref::from_legacy_str(&str) -> Option<Self>` plus number handling:

  | Kind | Accepts besides `<source>:<id>` |
  |---|---|
  | Track, Album, Artist | a JSON number `n` → `tidal:<n>`; an all-digit string `"n"` → `tidal:<n>` (1.x map keys) |
  | Art | a dashed UUID (8-4-4-4-12 hex, any case) → `tidal:<uuid>`; `http://…` / `https://…` → `url:<url>` |
  | Playlist | a dashed UUID → `tidal:<uuid>` |

  Anything else is an error. The types must work as `HashMap` / `BTreeMap` keys in `serde_json`
  (string keys in both directions).
- `refs::lenient` — `#[serde(with)]`/`deserialize_with` helpers for `Option<ArtRef>` and
  `Option<AlbumRef>` fields where an unreadable value must become `None` instead of failing the
  whole record (V2-D34: "anything else → `None`"). `null` and a missing field are `None`.
- `ArtistLink { artist: ArtistRef, name: String }`, serialized `{ "ref": "tidal:56", "name": "A" }`.
  It reads that shape and the 1.x `{ "id": 56, "name": "A" }` shape (`id` a number or a string);
  a missing `name` reads as `""`; neither `ref` nor `id` is an error. The behaviour of
  `crates/oxitide-app/src/stored_ref.rs` is the reference: its tests are the minimum to port.

**`quality`** — `Quality { Low, High, Lossless, Max }`: the same derives, serde form
(`rename_all = "lowercase"`) and `label()` as `oxitide_tidal::stream::Quality` (the TIDAL parameter
mapping stays in `oxitide-tidal`). `AudioFormat { codec: Option<String>, sample_rate: Option<u32>,
bit_depth: Option<u32>, channels: Option<u8>, bitrate_kbps: Option<u32> }` — the neutral
descriptor behind the V2-D18 format line.

**`replay_gain`** — `ReplayGain`, identical to `oxitide_tidal::stream::ReplayGain` (fields, derives,
serde).

**`error`** — `SourceError` (`thiserror`):

| Variant | Meaning | `is_transient()` | `is_track_unavailable()` |
|---|---|---|---|
| `Unavailable(String)` | the source cannot play this track (forbidden, region, file's volume absent) | no | yes |
| `NotFound(String)` | no such item | no | yes |
| `Auth(String)` | the session is gone; the user must sign in | no | no |
| `Network(String)` | a failure a retry may cure (transport, rate limit, 5xx) | yes | no |
| `Offline(String)` | the source knows it is offline | no | no |
| `Unsupported(String)` | the source has no such capability | no | no |
| `Other(String)` | anything else | no | no |

Each variant's `Display` shows its message; tests pin the strings.

**`stream`** — `Segment` and `StreamPlan`, moved in shape from
`crates/oxitide-audio/src/source.rs` (lines 1–90: fields, serde derives, `media_urls`,
`needs_he_aac`, `single`, `without_urls`, `from_segment`, and the free fn `is_he_aac`), using
core's `Quality` and `ReplayGain`. The JSON form must stay byte-compatible: cached `.fmp4.meta`
sidecars hold a serialized `StreamPlan`. A test deserializes a literal JSON written in the current
shape and round-trips it. Also `StreamSource { Segmented(StreamPlan), File(PathBuf),
Http { url: String, headers: Vec<(String, String)> } }` (spec §4.2). Do **not** move
`plan_from_info`, `fnv1a64`, the BTS/DASH parsing or the traits: that is T6 and M2.

### Shared test vectors (T5 implements the same table in TypeScript)

| Input | Kind | Result |
|---|---|---|
| `"tidal:77646170"` | Track | source `tidal`, id `77646170`, `tidal_id` 77646170 |
| `77646170` (number) | Track | `tidal:77646170` |
| `"77646170"` | Track | `tidal:77646170` |
| `"local:f3k9a"` | Track | source `local`, `tidal_id` `None` |
| `"jf-a1b2c3:item:with:colons"` | Track | source `jf-a1b2c3`, id `item:with:colons` |
| `"0f8fad5b-d9cb-469f-a165-70867728950e"` | Art | `tidal:0f8fad5b-d9cb-469f-a165-70867728950e` |
| `"https://images.tidal.com/x/y.jpg"` | Art | `url:https://images.tidal.com/x/y.jpg` |
| `"url:https://images.tidal.com/x/y.jpg"` | Art | source `url`, id `https://images.tidal.com/x/y.jpg` |
| `"0f8fad5b-d9cb-469f-a165-70867728950e"` | Playlist | `tidal:0f8fad5b-…` |
| `"oxitide:6f1c…"` (a UUID) | Playlist | source `oxitide` |
| `""`, `":x"`, `"tidal:"`, `"Tidal:1"`, `"1bad:x"`, `"http:x"`, `"not a ref"` | any | error |
| `"0f8fad5b-d9cb-469f-a165-70867728950e"` | Track | error (a UUID is not a track id) |

### Gates

`cargo fmt --all -- --check`; `cargo test -p oxitide-core`;
`cargo clippy -p oxitide-core --all-targets -- -D warnings`.

---

## T2 — preview identity and the 1.x data import (M0)

**Scope:** `crates/oxitide-app/` (a new `src/identity.rs`, `config.rs` paths, `main.rs`, `scheme.rs`
call sites, `hotkeys.rs` / `config.rs` defaults, `media_controls*.rs`, `updater.rs`,
`scrobble/credentials.rs`, `tauri*.conf.json`, `Cargo.toml`), `crates/oxitide-tidal/src/token_store.rs`
(keyring service), `docs/agents/app-shell.md` and `AGENTS.md` (document the switch). Spec: V2-D3,
V2-D4. Guide: `docs/agents/app-shell.md`.

**Why:** `main` is V2 from now on. Until 2.0 ships, any build of `main` (including `app:dev`) must
not read or write the owner's daily 1.x install: its data folder, keyring entry, `tidal://`
handler, hotkeys, remote port or media-session identity.

### What to build

1. **One build-time switch.** A cargo feature on `oxitide-app`, `release-identity`, **off by
   default**: without it the build is "OxiTide Preview". All identity values come from one module,
   `identity.rs` (constants selected by the feature); no other file hard-codes them.

   | Value | Preview (default) | Release (`release-identity`) |
   |---|---|---|
   | Product name / window title | `OxiTide Preview` | `OxiTide` |
   | Tauri `identifier` | `org.codeberg.zephulbr.oxitide.preview` | `org.codeberg.zephulbr.oxitide` |
   | Data root (`ProjectDirs` name) | `OxiTide Preview` | `OxiTide` |
   | Keyring service (TIDAL tokens, scrobble credentials) | `oxitide-preview` | `oxitide` |
   | `tidal://` registration (`scheme.rs`, deep-link `register_all`) | never | as today |
   | Remote default port | `47821` | `47820` |
   | Default global hotkeys | none bound | as today |
   | Log file prefix, MPRIS bus/desktop identity, SMTC identity, tray tooltip | preview-suffixed | as today |
   | Updater | off, with a reason shown where `UpdateSupport.reason` is shown | as today |

   `tauri.conf.json` becomes the preview identity (it is what `app:dev` and a plain `tauri build`
   use); a new overlay `tauri.identity-release.conf.json` restores the release values and is
   passed with `--config` together with `--features release-identity`. A unit test reads both JSON
   files and fails when a file's identifier / product name disagrees with `identity.rs`, so the
   two halves of the switch cannot drift. The keyring service in `oxitide-tidal` must stay
   injectable without a Tauri dependency (a constructor argument or a setter called at startup —
   not a cargo feature on `oxitide-tidal`).
2. **Import a copy of the 1.x data on first run** (preview identity only). When the preview data
   root has no import marker and a 1.x root exists, copy `config.toml`, `session.json`,
   `history.jsonl`, `track_flags.json`, the palette cache and any other state file the 1.x app
   writes there (list them from the code; `docs/agents/app-shell.md` names the persisted files).
   Not copied: the audio cache, logs, tokens (TIDAL needs a separate sign-in).
   - The 1.x root is opened read-only and never written, renamed or locked.
   - The copy is all-or-nothing per file (write `.tmp`, then rename) and runs before anything
     reads the config.
   - Write `import.json` in the preview root: `{ "version": 1, "imported_at": <RFC 3339 UTC>,
     "from": <path>, "files": [...] }`. Its `imported_at` is the import point that the 2.0 release
     build later uses to merge newer 1.x history (V2-D4 carry-over), so it is written even when
     nothing was found (with an empty list), and never rewritten.
   - Imported settings that would collide with 1.x are reset in the copy: the remote port (to the
     preview default) and the hotkey bindings (cleared).
   - The import logic takes the source and destination roots as arguments; tests run it on temp
     directories only (fresh preview root, existing marker, missing 1.x root, partial 1.x root,
     a failure mid-copy leaving no half-written file).
3. **Docs:** a short "Preview identity" section in `docs/agents/app-shell.md`; one line in
   `AGENTS.md` Commands for the release-identity build.

### Out of scope

The release-build adoption of the preview root and the 1.x migration (M7), installer/bundle
changes beyond the identity values, the version number, and the UI beyond text that already comes
from Rust.

### Gates

`npm --prefix ui ci` and `npm --prefix ui run build` first (`tauri::generate_context!` reads
`ui/dist`). Then `cargo fmt --all -- --check`; `cargo test --workspace`;
`cargo clippy --workspace --all-targets -- -D warnings`; and the same test + clippy with
`--features oxitide-app/release-identity` (both identities must compile and pass). Linux-only code
(`media_controls_linux.rs`) cannot be compiled on this machine: keep those edits minimal and list
them in the report for CI to check.

---

## T3 — audio key and fixtures

**Scope:** `crates/oxitide-local/src/audio_key.rs` (+ `pub mod audio_key;` in `lib.rs`),
`crates/oxitide-local/tests/`, `crates/oxitide-local/tests/fixtures/`,
`scripts/fixtures/` (the generator), `crates/oxitide-local/Cargo.toml`, the workspace
`symphonia` feature list if needed. Spec: V2-D6, V2-D32, V2-D9, §7 "audio key". This task is the
gate the spec puts before the scanner plan.

**Dependencies allowed:** `symphonia` (the workspace pin; add the codec/format features the 2.0
formats need: MP3, Ogg + Vorbis, AIFF, WAV, ALAC, on top of FLAC / isomp4 / AAC / PCM),
`xxhash-rust` (feature `xxh3`), and as **dev-dependency** `lofty` (tag rewrites in tests).
`THIRD_PARTY_NOTICES.md` is updated by the orchestrator, not here: report the licences.

### What to build

- `pub fn audio_key(path: &Path) -> Result<AudioKey, AudioKeyError>` and a reader-based variant
  for tests.
- `AudioKey { FlacMd5([u8; 16]), Packets(u128), Meta(u128) }`:
  - **`FlacMd5`** — FLAC whose STREAMINFO MD5 is non-zero: read from the header, no further I/O.
  - **`Packets`** — every other 2.0 format, and FLAC with a zero MD5: XXH3-128 over the compressed
    audio packets of the default audio track, in demuxer order, without decoding. Only packet
    payload bytes are hashed — no timestamps, no container metadata.
  - **`Meta`** — the demuxer cannot read the file to the end: XXH3-128 over duration + title +
    artist + album, given by the caller (`AudioKey::meta(...)`); `audio_key` returns the error
    that tells the caller to fall back (V2-D32 "partly unreadable audio").
- **Id encoding** (`AudioKey::id() -> String`, `AudioKey::from_id(&str)`): one method letter +
  lowercase RFC 4648 base32 without padding of the 16 bytes — `f…` (FlacMd5), `p…` (Packets),
  `m…` (Meta); 27 characters. `AudioKey::track_ref()` returns the core ref `local:<id>` once T1
  has landed; until then return the id string only and note it in the report.
- **Fixtures:** a Node script `scripts/fixtures/make-audio-fixtures.mjs` that builds every
  fixture with `ffmpeg` (present on the dev machine; the script fails with a clear message when
  it is missing) and writes them to `crates/oxitide-local/tests/fixtures/`. The fixtures are
  **committed** (tests must not need `ffmpeg`): about 1 s of a tone, mono, low rate, a few KB
  each. Needed: FLAC with MD5; the same FLAC with the MD5 zeroed (patch the 16 STREAMINFO bytes);
  MP3 with a Xing/LAME header; M4A (AAC); M4A (ALAC); WAV; AIFF; Ogg Vorbis; a truncated file for
  the `Meta` fallback. A `README.md` beside them says how they were made.

### Tests (the point of the task)

For **every** format: a `lofty` tag-only rewrite of a temp copy (change title/artist/album, add a
large comment so the tag block grows, add and remove embedded artwork) leaves the key unchanged;
renaming/moving the copy leaves it unchanged; a second fixture with different audio gives a
different key; the zero-MD5 FLAC gets a `Packets` key; the truncated file reports the fallback;
`id()` / `from_id()` round-trip and reject malformed ids. If a format's key **does** change
under a tag-only rewrite (for example because the demuxer hands out the Xing/LAME info frame or
an Ogg header packet), do not hide it: find out which bytes moved, fix the hashing rule if the
fix is principled (for example skipping non-audio packets by a documented rule), and report
exactly what you found. A format that cannot be made stable is reported, with the evidence.

### Gates

`cargo fmt --all -- --check`; `cargo test -p oxitide-local`;
`cargo clippy -p oxitide-local --all-targets -- -D warnings`.

---

## T4 — volume identity and library roots

**Scope:** `crates/oxitide-local/src/volume/` (`mod.rs`, `windows.rs`, `linux.rs`; + `pub mod
volume;` in `lib.rs`), `crates/oxitide-local/Cargo.toml`. Spec: V2-D7, V2-D37 (the "USB drive" /
"This PC" badge), §8 "removable-drive identity".

**Dependencies allowed:** `windows` (the version `oxitide-audio` uses, target-gated, only the
features needed), `libc` (Linux, target-gated), `serde` (the root type is stored in
`config.toml` later).

### What to build

- `VolumeId` — an opaque, serializable identity of a filesystem volume that survives drive-letter
  and mount-point changes: Windows volume GUID path (`\\?\Volume{…}\`) with the serial number as
  fallback when a volume has no GUID path; Linux filesystem UUID (from `/dev/disk/by-uuid` matched
  through the mount table), with a documented fallback for filesystems that have none.
- `LibraryRoot { volume: VolumeId, path_in_volume: String, label: Option<String> }` — a library
  folder stored as volume + path within the volume (forward slashes, no drive letter), plus:
  - `LibraryRoot::from_path(&Path) -> Result<LibraryRoot, VolumeError>`
  - `LibraryRoot::resolve(&self, &dyn VolumeLookup) -> Option<PathBuf>` — the folder's current
    absolute path, or `None` while its volume is absent.
- `VolumeInfo { id, mount_point, label, kind: VolumeKind { Internal, Removable, Network, Unknown } }`
  and `list_volumes() -> Vec<VolumeInfo>`.
- The OS calls sit behind a small trait (`VolumeLookup`) so everything above them is tested with
  a fake: a root follows its volume from `E:\` to `F:\`; an absent volume resolves to `None` and
  comes back; two roots on one volume; path normalisation (case kept, separators unified,
  trailing separators dropped); serde round trip of `LibraryRoot` in TOML-friendly form (plain
  strings). Network volumes are reported as `Network` so the caller can refuse them (2.0 does not
  support NAS/SMB roots).
- Real-OS tests on Windows: the system drive has a volume id and `from_path` + `resolve` round
  trip a temp directory. Linux code cannot run on this machine: type-check it with
  `rustup target add x86_64-unknown-linux-gnu` and
  `cargo check -p oxitide-local --target x86_64-unknown-linux-gnu`, and say in the report that it
  is compiled but not run.

### Gates

`cargo fmt --all -- --check`; `cargo test -p oxitide-local`;
`cargo clippy -p oxitide-local --all-targets -- -D warnings`; the Linux `cargo check` above.

---

## T5 — UI ref helpers

**Scope:** `ui/src/lib/refs.ts`, `ui/src/lib/refs.test.ts`, `ui/src/lib/artwork.ts`,
`ui/src/lib/artwork.test.ts` (extend or create). No call site changes: that is T10. Spec: V2-D19,
V2-D20, V2-D30, V2-D34. Guide: `docs/agents/ui.md`.

### What to build

- `refs.ts` (pure logic, node test environment):
  - `type Ref = \`${string}:${string}\`` and the aliases `TrackRef`, `AlbumRef`, `ArtistRef`,
    `PlaylistRef`, `ArtRef`;
  - `makeRef(source, id)`, `tidalRef(id: number | string)`, `parseRef(value) → { source, id } | null`,
    `refSource(ref)`, `refId(ref)`, `tidalId(ref) → number | null`, `isRef(value)`;
  - `trackRefFromLegacy(value: number | string)`, `artRefFromLegacy(value)`,
    `playlistRefFromLegacy(value)` — the same rules and the same vectors as the table in T1
    ("Shared test vectors"): source keys `[a-z][a-z0-9-]{0,31}`, `http` / `https` never a source,
    the id is everything after the first colon.
- `artwork.ts`: `coverUrl(art, size)` accepts an `ArtRef` — `tidal:<uuid>` builds today's CDN URL,
  `url:<absolute url>` returns the URL — and keeps accepting today's inputs (a bare dashed UUID,
  an absolute `http(s)` URL), so every existing caller keeps working unchanged. `local:<hash>`
  returns `""` for now (the artwork protocol arrives with M3). `artistArt` and `collageCovers`
  keep their behaviour.

### Gates

`npm --prefix ui ci`; `npm --prefix ui run check`; `npm --prefix ui test`.

---

## T6 — the engine off `oxitide-tidal`

**Scope:** `crates/oxitide-audio/` (all of it), `crates/oxitide-tidal/` (`Cargo.toml`, `src/lib.rs`,
`src/stream.rs`, `src/error.rs`, a new `src/source.rs`, `mpd.rs` moved in, tests),
`crates/oxitide-app/` (`Cargo.toml` and only the Rust edits the compiler demands, `player.rs`
first), `AGENTS.md` (Architecture), `docs/agents/audio.md`. Spec: V2-D24, V2-D25. Guide:
`docs/agents/audio.md`.

**Goal:** `oxitide-audio` depends on `oxitide-core` and no longer on `oxitide-tidal`, with **no
change in behaviour**: same playback, same cache files, same error codes and the same
user-visible error text. Track ids stay `u64` here; they become refs in T9.

### What to build

1. **`oxitide-tidal` uses core's types.** `oxitide_tidal::stream::{Quality, ReplayGain}` become
   re-exports of `oxitide_core`'s. `Quality::tidal_param` / `from_tidal_param` cannot stay
   inherent methods on a foreign type: turn them into functions (or an extension trait) in
   `oxitide-tidal` and update their callers.
2. **Manifest parsing moves to `oxitide_tidal::source`:** `plan_from_info`, the BTS manifest, the
   DASH/`mpd.rs` parser, `DASH_MIME` / `BTS_MIME`, `manifest_hash` + `fnv1a64`, `derive_quality`,
   with their tests. It returns core's `StreamPlan`. Manifest and MPD failures become
   `oxitide_tidal::Error` variants whose `Display` is exactly today's text (`manifest error: …`,
   `mpd parse error: …`). The manifest hash must not change by one bit: it names the cache files.
3. **`impl From<oxitide_tidal::Error> for SourceError`** in `oxitide-tidal`, table-tested:

   | `oxitide_tidal::Error` | `SourceError` |
   |---|---|
   | `Unauthorized` | `Auth` |
   | `Forbidden` | `Unavailable` |
   | `NotFound` | `NotFound` |
   | `RateLimited`, a transient `Http`, `Api` 500/502/503/504 | `Network` |
   | everything else (incl. manifest/MPD errors, `Auth(String)`, `Json`, `Io`) | `Other` |

   `is_transient()` and `is_track_unavailable()` must give the same answer after the conversion
   as the engine gives today for the same TIDAL error. The message keeps today's rendering:
   what the engine printed as `tidal error: <e>` still prints exactly that; a manifest error
   still prints `manifest error: <text>`.
4. **`oxitide-audio`:** drop the `oxitide-tidal` dependency (also as a dev-dependency). Use core's
   `Quality`, `ReplayGain`, `Segment`, `StreamPlan`, `is_he_aac` and delete the engine's own
   copies (`source.rs`, `mpd.rs`). `Error::Tidal` becomes `Error::Source(#[from] SourceError)`;
   `Error::is_track_unavailable` and `is_transient` keep their truth tables (the engine's own
   `Error::Unsupported` still skips); the `"auth"` event code comes from `SourceError::Auth`.
   Remove `Error` variants nothing constructs any more. Engine tests change only mechanically
   (their fake resolvers return the mapped `SourceError`). `tests/pipeline.rs` spans both crates:
   keep its coverage without a TIDAL dependency in `oxitide-audio` (build the plan by hand, or
   move the cross-crate part to `oxitide-app` or `oxitide-tidal` tests).
5. **`oxitide-app`:** `TidalResolver` calls `oxitide_tidal::source::plan_from_info` and converts
   errors with the `From` impl. Nothing else changes beyond imports.
6. **Docs:** the crate layout in `AGENTS.md` (Architecture) and any path in
   `docs/agents/audio.md` that moved.

### Rules specific to this task

- Engine tests run on wall-clock time (`docs/agents/audio.md`, "tests"). A test that fails once
  and passes on a re-run is not "fine": report its name. Do not touch pacing or timeouts.
- Do not reformat or reorder code you are not changing; `engine.rs` is 10k lines and the diff
  must stay reviewable.
- No new dependencies (`oxitide-core` is a workspace crate).

### Gates

`npm --prefix ui ci` and `npm --prefix ui run build` first. Then `cargo fmt --all -- --check`;
`cargo test --workspace`; `cargo clippy --workspace --all-targets -- -D warnings`;
`cargo tree -p oxitide-audio -e normal,dev -i oxitide-tidal` must report that the package is not
a dependency.

---

## T7 — tag reading and grouping keys

**Scope:** `crates/oxitide-local/src/tags/` (+ `pub mod tags;` in `lib.rs`), a private
`crates/oxitide-local/src/base32.rs` (the base32 functions move out of `audio_key.rs` so ids
share one encoder; that is the only edit allowed in `audio_key.rs`),
`crates/oxitide-local/tests/tags.rs`, `crates/oxitide-local/Cargo.toml`. Not `src/volume/`
(T4). Spec: V2-D6 (tags belong to locations), V2-D13 (explicit flag, lyrics), V2-D29 (indexed
fields, album grouping, artist splitting, derived ids), V2-D30 (artwork choice).

**Dependencies allowed:** `lofty` becomes a normal dependency (it is a dev-dependency today);
`xxhash-rust` (present). Nothing else: no Unicode-normalisation crate (see "Report").

### What to build

Everything the scanner needs from **one file**, as pure functions of the file (no database, no
directory walking, no thumbnails):

- `read_tags(path) -> Result<FileTags, TagError>` — the indexed fields of V2-D29:
  title; display artist (the tag's string as written); `artists: Vec<String>` (split, below);
  album; album artist; track no / total; disc no / total; year; `genres: Vec<String>`;
  ReplayGain (`oxitide_core::ReplayGain`: `REPLAYGAIN_TRACK_GAIN` / `_PEAK` / `ALBUM_GAIN` /
  `_PEAK` in their Vorbis, ID3 `TXXX`, MP4 freeform and APE spellings; gain strings such as
  `-6.54 dB`); `explicit: Option<bool>` (MP4 `rtng`, `ITUNESADVISORY`; `None` when the file says
  nothing); `has_lyrics` (embedded lyrics present); `compilation` (`COMPILATION` / `TCMP` /
  `cpil`); MusicBrainz artist id(s) and album-artist id when present; the format
  (`oxitide_core::AudioFormat` + duration); and whether an embedded front cover exists.
  A file with no tags at all is `Ok` with empty fields, not an error. Formats: FLAC, MP3, M4A
  (AAC and ALAC), WAV, AIFF, Ogg Vorbis.
- **Artist splitting** (V2-D29): several values of a multi-value field (repeated Vorbis
  `ARTIST`, ID3v2.4 null-separated values, MP4 repeated atoms) and `;` inside a value. Never `/`,
  `&`, `,` or "feat.": `AC/DC`, `Simon & Garfunkel` and `Earth, Wind & Fire` stay one artist.
  Each name is trimmed; empty names are dropped; order is kept; duplicates (after
  normalisation) are dropped. Genres split the same way.
- **Normalisation** `normalize_name(&str) -> String`: Unicode lowercase, trim, runs of
  whitespace collapsed to one space. Used for grouping only; display strings are never changed.
- **Grouping keys and derived ids** — deterministic, so a rebuilt index reproduces them:
  - album: with an album artist → (normalised album artist, normalised album title); without
    one → (`folder_key` given by the caller, normalised album title). No album title → no album
    (`None`). `is_compilation` = the compilation flag, or an album artist equal to
    "Various Artists" after normalisation; it marks the album, it does not change the key.
  - artist: the MusicBrainz artist id when the file has one for that artist, else the
    normalised name.
  - `album_ref(...) -> AlbumRef` / `artist_ref(...) -> ArtistRef`: `local:<id>` where the id is
    one kind letter (`b` album, `r` artist) + base32 of XXH3-128 over an unambiguous encoding of
    the key (length-prefixed parts, a tag for which key form was used), in the style of
    `AudioKey::id`.
- **Artwork inputs** (V2-D30), no decoding and no resizing: `embedded_front_cover(path) ->
  Result<Option<Cover>, TagError>` (`Cover { mime, data }`; the front cover, else the first
  picture); `folder_cover(dir) -> Option<PathBuf>` (`cover` / `folder` / `front` with `.jpg` /
  `.jpeg` / `.png`, case-insensitive, in that priority); `art_ref(bytes) -> ArtRef`
  (`local:` + `a` + base32 of XXH3-128 of the image bytes).

### Tests

Built from the committed fixtures (`tests/fixtures/`, see its README) on temp copies retagged
with `lofty`; add fixtures only if a case cannot be produced that way. Per format: every indexed
field round-trips. Then: the splitting table (the names above, `;` with spaces, repeated fields,
empty and duplicate values); ReplayGain spellings and malformed values (ignored, not errors);
year from `2019`, `2019-05-01` and garbage; `explicit` three states; compilation both ways;
grouping-key cases (same album under different case/whitespace → same ref; same title under two
album artists → different refs; no album artist → folder decides; no title → none; a MusicBrainz
id wins over the name; ids are stable across runs: pin two literal ids); a file without tags;
a non-audio file (error); folder cover priority and case; embedded cover vs none.

### Report

Besides the usual: which tag fields each format actually stores each value in (a table); what
`lofty` does **not** give you directly and how you read it; and whether names that differ only
in Unicode normalisation form (NFC vs NFD, common with files tagged on macOS) end up as
different albums/artists with this rule — measure it with a test, do not fix it, and say what a
fix would need.

### Gates

`cargo fmt --all -- --check`; `cargo test -p oxitide-local`;
`cargo clippy -p oxitide-local --all-targets -- -D warnings`.

---

## T8 — `local.db`: SQLite helpers, schema and the write path

**Scope:** `crates/oxitide-local/src/db/` (file-level SQLite helpers), `src/index/` (the Local
index), `pub mod` lines in `lib.rs`, `crates/oxitide-local/tests/index.rs`,
`crates/oxitide-local/Cargo.toml`. Spec: V2-D6, V2-D7, V2-D8, V2-D23, V2-D29, V2-D31 (the
`local.db` column of the unreadable-file table), §7 (identity tests).

**Dependency allowed:** `rusqlite` with `bundled` (report the version, its licence and
SQLite's, and whether FTS5 is compiled in: prove it with a test that creates an FTS5 table).

### What to build

- **`db`** — what both databases need (`library.db` in `oxitide-app` reuses it later):
  - open with WAL and a caller-chosen `synchronous` level; `PRAGMA quick_check` on open;
  - schema versions through `PRAGMA user_version` and an ordered list of migrations, each in one
    transaction;
  - the open outcome as data: `Ready`, `Newer { found, supported }`, `Corrupt { reason }`
    (open fails, not a database, or `quick_check` fails), plus helpers that rename the file aside
    as `<file>.newer-v<N>` / `<file>.corrupt-<UTC timestamp>` together with its `-wal` / `-shm`
    files. The policy (rebuild or restore) is the caller's;
  - **one writer thread per file** (V2-D23): a small actor that owns the write connection and
    takes closures or commands over a channel, with a way to wait for a result and a clean
    shutdown on drop (joinable; it must be droppable from inside an async context, like
    everything an engine owns: see `AGENTS.md`, "Player teardown"). Reads use their own
    connections. No `rusqlite` call may run on an async runtime thread.
- **`index`** — `local.db` as V2-D29 describes it, `synchronous=NORMAL`:
  - tables `tracks` (id = the audio key id; format; primary location), `locations` (one row per
    file: track, root, relative path, size, mtime, available, and that file's indexed tags),
    `albums`, `artists`, `track_artists` (role, position), `art` (content hash, origin, size),
    `analysis` (version, audio key, features JSON; the table only, nothing writes it yet), and
    an FTS5 table over title / artists / album, one row per location;
  - a location is listed as soon as its tags are read and stays **indexing** (no track) until
    its audio key is known (V2-D8);
  - the write path the scanner needs: add or update a location from `tags::FileTags`
    (+ root, relative path, size, mtime, folder key, art ref), attach its audio key (creating
    the track or joining an existing one: same key in several files = one track with several
    locations), remove a location, mark every location of a root available / unavailable,
    "forget missing", and the unchanged-file check by size + mtime;
  - the reads needed to test it: a track by ref with its locations (primary first, then
    available ones), the locations of an album, counts per table.
  - Opening `local.db` applies the V2-D31 policy for a rebuildable cache: a newer or corrupt
    file is renamed aside and an empty database is created, and the outcome says so.

Library browsing queries, search and the scanner itself are later tasks; do not build them.

### Tests (§7, "identity")

With temp directories and synthetic `FileTags` (no audio decoding needed): move, rename, tag
edit, and move + tag edit keep the track id; the same audio key in two files is one track with
two locations, each with its own tags; the same audio on an album and on a compilation is
listed under both albums; **deleting `local.db` and replaying the same inputs reproduces the
same track, album and artist ids**; a root going unavailable hides nothing and deletes
nothing, and comes back; "forget missing" removes only unavailable locations and the tracks
left without any; indexing rows have no track and no ref. `db`: each migration runs once and
in order; a newer `user_version`, a truncated file and garbage bytes each give the right
outcome and the right renamed file; the writer actor serialises concurrent writes, reports a
failed write to its caller, and shuts down cleanly when dropped inside a Tokio runtime.

### Gates

`cargo fmt --all -- --check`; `cargo test -p oxitide-local`;
`cargo clippy -p oxitide-local --all-targets -- -D warnings`;
`cargo check -p oxitide-local --target x86_64-unknown-linux-gnu` will fail on the bundled C
build when no Linux C toolchain is installed: try it, and report what happened.

**Landed (`3dab89e`) with two differences from V2-D29**, both decided in review: artist credits
are per location (`location_artists`, roles `artist` and `album_artist`) because V2-D6 gives
tags to locations; and the index derives the folder key itself (the root-relative directory),
so a folder-keyed album keeps its id when the library moves to another drive. Its rule for
every later writer: **the incremental state equals a rebuild's state**
(`tests/index.rs::the_incremental_state_equals_a_rebuild`).

---

## T12 — the scanner

**Scope:** `crates/oxitide-local/src/scan/` (+ `pub mod scan;`), `crates/oxitide-local/tests/scan.rs`,
`crates/oxitide-local/Cargo.toml` only if needed. Spec: V2-D7, V2-D8, V2-D9, V2-D30 (artwork
choice), V2-D32 ("partly unreadable audio"), V2-D33 (leftover temp files), §7.

**No new dependencies.**

### What to build

One blocking function that brings the index in step with the folders, and nothing else (no
thread of its own, no watching, no OS priority: the app task that hosts it decides those):

- `scan(index, roots, lookup, options, observer) -> ScanReport`, where `lookup` is a
  `&dyn VolumeLookup`, `observer` receives progress (`phase`, `done`, `total`) and can cancel, and
  `options` carries *prefer folder image over embedded art* (V2-D30).
- **Per root:** resolve it through `lookup`. An absent volume marks the root's locations
  unavailable and is otherwise left alone: a scan never removes entries of an absent volume. A
  present root is walked (directory symlinks and junctions are not followed; hidden and system
  entries are skipped) for the 2.0 formats by extension (`flac`, `mp3`, `m4a`, `wav`, `aiff` /
  `aif`, `ogg` / `oga`).
- **Incremental:** a file whose size and mtime match its location is not opened at all. A new
  or changed file gets its tags and cover in one parse (`tags::read_tags_and_cover`), then its
  audio key. A location under a present root whose file is gone is removed.
- **Two passes, so the library appears at once (V2-D8, S11 "first tracks listed"):** pass 1
  reads tags for every new or changed file and writes locations in bursts; a FLAC whose
  STREAMINFO MD5 gives the key for free is attached in the same pass. Pass 2 computes the
  remaining keys (a full read each) and attaches them. Progress reports both passes.
- **Artwork (V2-D30):** embedded front cover first, else the folder image; the option flips the
  order. The art ref is the content hash of the chosen image's bytes; a folder image is read and
  hashed once per directory per scan.
- **Damaged files:** a file whose tags cannot be read is reported and skipped, never fatal. A
  file whose audio cannot be read to the end gets a `Meta` key from its duration, title, artist
  and album (V2-D32), and the report lists it as "cannot be identified reliably".
- **Leftovers:** a `.<name>.oxitide-tmp` file (a crashed tag write, V2-D33) found in a scanned
  folder is deleted; nothing else is ever deleted or written in a library folder.
- **Cancel:** checked between files; what was written stays consistent (bursts are
  transactions) and the next scan continues from there.
- `ScanReport`: counts (seen, unchanged, added, updated, removed, keyed, failed), the per-file
  failures with reasons, the roots found unavailable, and durations per pass.

### Tests

On temp directories holding copies of the committed fixtures (`tests/fixtures/`), with a fake
`VolumeLookup` where a volume must disappear: a first scan lists every file and keys it; a
second scan opens **no** file (prove it by counting opens through a seam in the scanner, not by
timing); a moved or renamed file keeps its track id; a retag (with `lofty`) keeps the id and
updates the tags; a deleted file's location goes; the same audio in two folders is one track
with two locations; an absent volume marks its root unavailable and removes nothing, and its
return makes it available again without re-reading unchanged files; the truncated fixture gets
a `Meta` key and is in the report; a non-audio file and an unsupported extension are ignored; a
leftover `.x.flac.oxitide-tmp` is removed and a file merely *named* like one of the user's is
not; folder image versus embedded cover, both orders; cancel mid-scan, then a second scan
finishes the work; and **deleting `local.db` and scanning again reproduces every track, album
and artist id**.

### Gates

`cargo fmt --all -- --check`; `cargo test -p oxitide-local`;
`cargo clippy -p oxitide-local --all-targets -- -D warnings`.

---

## T17 — the wall-clock flakes in the engine and perf tests

**Scope:** test code only, in `crates/oxitide-audio/src/engine.rs` (the `tests` module and its
helpers) and `crates/oxitide-app/src/perf.rs` (its `tests` module). Guide: `docs/agents/audio.md`
(the rules for engine tests) and `plans/notes/2026-11-11-v1-retro.md` ("The flaky engine tests":
the diagnosis method and the fixes that worked).

The five tests named under "Waves" above fail under load, and the first fails on an idle
machine about one run in ten. `AGENTS.md`: a test that passes only on a retry is a bug. For each:
reproduce it (a stress loop, and three test binaries at once as in the retro), find the cause in
the **test** (an unpaced helper, a read that races the end of a short fixture, a wait that
cannot succeed, a bound that assumes an idle core), fix it with the helpers that already exist
(`paced_engine_with`, `TRANSITION_PACE`, `wait_for`), and show the result as failures per
number of runs before and after, idle and stressed. No engine (non-test) code changes: if a
failure turns out to be a real engine bug, stop and report it with the evidence. A test must
not be weakened, loosened to pass, deleted or ignored.

**Gates:** `cargo fmt --all -- --check`; `cargo test -p oxitide-audio` (20 runs, 0 failures);
`cargo test -p oxitide-app perf::` (50 runs); `cargo clippy --workspace --all-targets -- -D warnings`.

## T18 — the perf and smoke scripts follow the build's identity

**Scope:** `scripts/perf/*.ps1`, `scripts/perf/*.mjs` where a data path or process identity is
named, `scripts/smoke/*.ps1`, `docs/agents/perf.md`, `scripts/perf/check.test.mjs` if needed.
Guide: `docs/agents/perf.md`, `docs/agents/app-shell.md` ("Preview identity").

Since T2 a build of `main` is "OxiTide Preview" with its own data root, while these scripts
still back up, restore, watch and clear `%APPDATA%\OxiTide` (the owner's 1.x folder). Each
script takes the identity it works on (default: preview, the identity of a plain build of
`main`; `release` for a `release-identity` build) and derives every path from it in one place;
a script that backs up and restores state refuses to run when the folder it is about to touch
does not belong to the identity of the executable it is about to launch. Nothing in this task
runs the app, a corpus or a smoke: the scripts are changed and their pure parts tested
(`node --test`, or Pester-free PowerShell functions exercised with temp folders).

**Gates:** `node --test scripts/perf/check.test.mjs`; `node --test scripts/release/release.test.mjs`;
a parse check of every changed `.ps1`
(`[System.Management.Automation.Language.Parser]::ParseFile`), and the new tests.

---

## T9a / T9b / T10 — refs through the engine, the app and the UI

**Inventory:** `plans/notes/2026-11-12-v2-ref-boundary-inventory.md` lists every type, command,
event, file and UI consumer that carries an id, with `file:line`. It is the map for these three
tasks; this section is the contract. Where the two differ, this section wins.

**Landing:** the IPC payload changes shape at runtime as soon as `QueueItem` holds refs, while
the UI's hand-written types keep compiling. So the three tasks are reviewed on their branches
and land on `main` together: T9b builds on T9a's branch, T10 runs beside them against the
contract below.

### The contract (the state after all three)

**Rule (V2-D20):** shared surfaces carry refs; TIDAL-only commands and DTOs keep TIDAL's numeric
ids and build refs where they hand something to a shared surface. Every ref input is read with
core's tolerant deserializer (a number or a 1.x shape still works); every output is the
canonical string.

| Surface | Wire shape |
|---|---|
| `QueueItem` (commands, `state` / `now_playing` events, session, remote queue page) | `track_id: TrackRef`, `album_id?: AlbumRef \| null`, `artist_refs?: { ref: ArtistRef, name }[]` (core's `ArtistLink`), `cover?: ArtRef \| null`; other fields unchanged |
| `beat` event, `scrobble://scrobbled` | `track_id` / the payload is a `TrackRef` |
| `favorite_changed`, phone SSE `favorite` | `{ kind, id, favorite }` with `id` the ref of that kind (`tidal:<n>`) |
| `get_history_page`, `get_stats` | ids are refs (`track_id`, `album_id`, `artist_refs`, `cover`) |
| `get_play_counts` | takes `Vec<TrackRef>`, returns `track_id: TrackRef` (history is keyed by ref) |
| `get_lyrics` | takes a `TrackRef`; `LyricsDto.track_id: TrackRef`; a non-`tidal` ref has no lyrics until M5 |
| `analyze_cover` | takes an `ArtRef`; `tidal:<uuid>` and `url:` on TIDAL's image host are analysed, anything else is "no palette" |
| `get_restored_session`, `set_play_source` | `play_source: PlaylistRef \| null`, `play_from.track_ids: TrackRef[]` |
| Phone wire (`RemoteTrack`, `QueuePage`, shared RPC methods) | `trackId: TrackRef`, `cover: ArtRef`; the TIDAL-host rule stays: a phone-supplied cover is kept only as `tidal:<uuid>` or `url:` on `resources.tidal.com` / `images.tidal.com` |
| Stay numeric (TIDAL-only) | every catalog / page / search / favorites-list / playlist / folder / profile / radio / mix command and DTO (`Track.id`, `Album.id`, TIDAL `ArtistRef { id, name }`, `PageItem`), `play_track_ids`, `play_page_items` (inputs), `set_favorite_*`, `get_favorite_ids`, `get_track_flags`, `get_album_release_dates`, `add_playlist_tracks` |

**Files on disk** (reads follow V2-D34; writes are canonical):

| File | Written as |
|---|---|
| `session.json`, `history.jsonl` | `track_id`, `album_id`, `artist_refs` as today's ref strings; `cover` as an `ArtRef`; `play_source` as a `PlaylistRef`; `play_from.track_ids` as `TrackRef`s |
| `cache/track_flags.json`, `cache/lyrics.json` | map keys `tidal:<n>` |
| `cache/palettes.json` | keys `<room>\|<ArtRef>` (the room prefix exists since cache version 6; V2-D34's row predates it) |
| `cache/album_dates.json` | unchanged, numeric keys: the store is TIDAL-only (not in V2-D34; recorded here) |
| audio cache | `tidal:<n>` keeps the 1.x names `<n>-<quality>-<hash>.fmp4`; any other source encodes as `<source>=<id with every byte outside [A-Za-z0-9._-] percent-encoded>-<quality>-<hash>.fmp4` (never starts with a digit, so the two forms cannot collide; `find_offline` handles both) |
| perf JSONL | `track_id` is the ref string |

**Outside the app:** Discord's "open in TIDAL" button and URL exist only for `tidal` refs; the
MPRIS track object path is built from the ref with every character outside `[A-Za-z0-9_]`
encoded; SMTC / MPRIS / Discord artwork URLs are built only from `tidal:` and trusted `url:` art
refs.

### T9a — the engine and the boundary

**Scope:** `crates/oxitide-audio/` (all), `crates/oxitide-app/src/` (`player.rs`,
`stored_ref.rs` removed, and the edits the compiler forces elsewhere), `scripts/perf/` (only
what reads `track_id`), `AGENTS.md` ("New `QueueItem` literals…" rule), `docs/agents/audio.md`.
Inventory sections A.1, G, H1, H2, H8, H10 and "T9a" in I.

- `QueueItem` takes the contract's types; the engine's own `ArtistRef { id, name }` is deleted
  in favour of core's `ArtistLink`.
- `StreamResolver::resolve(&self, track: &TrackRef, quality)`. `TidalResolver` resolves `tidal`
  refs and returns `SourceError::Unsupported` for any other source (the router is M2).
- `CacheKey` holds a `TrackRef`; file names per the table above; `find_offline(&TrackRef, …)`.
  A test pins that `tidal:77646170` still produces `77646170-lossless-<hash>.fmp4` and that a
  1.x cache directory is found offline.
- `position_track` stops being an `AtomicU64` with `0` as "none"; every engine-side id (pending
  seek and plan, session outcome, beat clock and cache, perf events) is a `TrackRef`. No ref is
  hashed or cloned per audio buffer: keep what the hot path touches as cheap as it is today.
- `stored_ref.rs` is replaced by core's serde (`Ref`, `ArtistLink`, `refs::lenient`): once the
  queue holds refs, the saved session and history must write any source, not only `tidal:`.
  Its tests move to assertions on the real `SessionItem` / history record types.
- The app compiles: every `QueueItem` it builds from a TIDAL DTO uses `TrackRef::tidal(id)` and
  friends; every place that needs TIDAL's number uses `tidal_id()` and handles `None` (skip,
  disable, or a clear error; never `unwrap`, never `0`).

Engine tests change mechanically only. No pacing or timeout changes.

**Gates:** as T6, plus `node --test scripts/perf/check.test.mjs`.

### T9b — the app's shared surfaces and saved files

**Scope:** `crates/oxitide-app/src/` (history, session, track flags, lyrics, artwork, autoplay,
scrobble, media controls, discord, remote, commands, state), `docs/agents/app-shell.md`.
Builds on T9a's branch. Inventory sections A.2, B (MIXED and SHARED rows), C, D, E, H3–H9, H11.

- Every shared command, event and wire type reaches the contract's shape; the TIDAL-only rows
  stay as they are.
- In-memory stores keyed by a shared id (history and its stats, play counts, flags, lyrics,
  autoplay's seen set, content filters, scrobble tracker) are keyed by ref.
- Files are written in the table's forms and read in every 1.x form (V2-D34). Each reader gets a
  test with a literal 1.x sample taken from the current writer's output (T11 adds fixtures from
  real files later).
- The three cover producers (`media_controls::cover_url`, `ArtworkService::url`, the RPC's
  `trusted_cover`) take an `ArtRef` and share one function that decides what may be fetched.
- Discord, MPRIS and SMTC follow "Outside the app" above.
- `remote/rpc.rs`: the `ALLOWLIST` / `NOT_EXPOSED` test still passes; shared methods take refs.

**Gates:** as T6, in both identities (`--features oxitide-app/release-identity`).

### T10 — the UI

**Scope:** `ui/src/` (all), `ui/design/` only if something visible changes (nothing should),
`scripts/perf/drive.mjs`. Inventory sections F, G (UI), H9, H11–H14.

- `lib/api.ts` matches the contract. The single `ArtistRef` interface splits in two: TIDAL's
  `{ id: number, name }` (catalog DTOs) and the queue's `ArtistLink { ref, name }`.
- Boundaries build refs: `trackToQueueItem`, `historyToQueueItem`, page-item and remote
  conversions use `lib/refs.ts`. Shared code compares refs; code that calls a TIDAL-only command
  from a shared surface (queue rail info, player bar playlist picker, history flags, name links)
  goes through `tidalId(ref)` and hides or disables the action when it is `null`.
- Stores keyed by a shared id are keyed by ref (`playSource`, `trackFlags`, `scrobbled`,
  `favorites`, lyrics, play counts); `favorites` converts at the three numeric TIDAL calls.
- Album and artist routes carry a ref (V2-D20); TIDAL views take `tidalId(ref)`. Persisted
  route history (`oxitide.nav`) with numeric ids still loads. Sort-memory keys keep their
  current text for TIDAL pages so saved sorts survive.
- `coverUrl` callers pass the `ArtRef` through unchanged. `src/lib/refs.ts` joins the phone
  remote's import allowlist (`src/remote/imports.test.ts`), and `artwork.ts` may then use it.
- No `Number(ref)`, no `as number` on an id, no `any`: drag payloads, menu ids and `data-*`
  attributes carry refs as strings (inventory H14 lists the easy-to-miss ones).
- Nothing visible changes. Tests: every changed store and boundary function; the existing
  suites updated mechanically.

**Gates:** `npm --prefix ui ci`; `npm --prefix ui run check`; `npm --prefix ui test`.
