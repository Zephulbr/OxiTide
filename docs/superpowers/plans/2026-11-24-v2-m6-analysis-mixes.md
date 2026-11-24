# V2 M6: audio analysis, AutoMix stored features, local mixes (plan)

- **Date:** 2026-11-24
- **Status:** Planned. Wave 1 (T42, T44) is written in full; later tasks are outlines, written in
  full when each starts, from the "As landed" notes of the ones before it (as M4 and M5 did). Two
  agents at a time.
- **Spec:** `docs/superpowers/specs/2026-10-17-oxitide-v2-modular-sources-design.md`, milestone M6:
  "Audio analysis + AutoMix stored features; local mixes — visible change: mixes and smoother local
  transitions". Decisions: V2-D14 (analysis), V2-D28 (its scope, scheduling, toggles, costs),
  V2-D15 (local mixes), V2-D11 (the combined Home: "personal shelves from every source, TIDAL
  editorial rows labelled and last"; deferred from M4 to here), V2-D42 (S16, playback during
  analysis).
- **Previous:** `2026-11-18-v2-m5-feature-matrix.md` (M5, all landed 2026-11-24; its "As landed"
  notes). Owner smokes still open: `notes/2026-11-18-v2-m3-m4-smoke.md`,
  `notes/2026-11-24-v2-m5-smoke.md`.
- **Run as:** `2026-11-12-v2-m0-m1-foundations.md`, "How this plan is run" and "Rules for every
  delegated task": each task in its own worktree, briefed to reset to its base commit first,
  reviewed and squash-merged onto the integration branch with every gate run on the merge.

## What is on `main` for M6

- `crates/oxitide-audio/src/automix.rs`: the live AutoMix. `features(tail, head)` measures a pair
  (`TransitionFeatures`: ending kind, decline, trailing/lead silence, cold open, intro, body levels;
  levels include ReplayGain), `analyze_beats(clip)` makes a `BeatGrid`, `plan_transition(tail,
  head, settings)` plans from the clips (`engine.rs` `plan_from`, the held-back tail and the
  pre-read head, normalized); beat analysis can finish late (`late_fallback`).
- `oxitide-local`'s `local.db` already has `analysis (track_id → tracks(id) ON DELETE CASCADE,
  version, features TEXT)`; `tracks.id` **is** the audio key (V2-D29/D32), so a changed audio key is
  a new track row and its old analysis goes with the old row. The index has `year`, `genre` per
  location, but **no "added" time**.
- History: `history.rs` `HistoryStore` (`history.jsonl`, capped at `history.max_entries`, default
  10,000 records: `track_id`, `started_at`, `listened_ms`, `completed`, names, `album_id`),
  `play_counts(ids)`, `stats`.
- Home (`ui/src/views/Home.svelte`) is TIDAL's: `home` is in `TIDAL_ROUTES` (`lib/sourceGate.ts`), so
  a Local-only user has no Home (the start route is `local-albums`).
- The scan host lowers its thread to background priority (`scan_host.rs` `lower_priority`); the
  perf harness is off unless `OXITIDE_PERF_SCENARIO` is set (`perf.rs`).

## Tasks

| Task | Area | What | Depends on |
|---|---|---|---|
| T42 | audio | AutoMix *measure* / *plan from measures*; the whole-track analysis function and its stored form | — |
| T44 | local + app | Rule-based local mixes (backend): "added" time in the index, shelves over the index and history | — |
| T43 | local + app + ui | The background analysis job, stored analyses, the engine using them, Settings toggles, S16 | T42 |
| T45 | ui | The combined Home (shared, Local shelves + TIDAL's) and the mix page | T44 |
| T46 | app + ui | Feature-based mixes: "similar vibe" from a seed, flow-ordered mixes | T43, T45 |

Waves: **1** T42 + T44 (disjoint: `oxitide-audio` vs `oxitide-local` index + `oxitide-app` mixes).
**2** T43 + T45. **3** T46.

---

## T42 — AutoMix measures and the track analysis (audio)

**Scope:** `crates/oxitide-audio/` only (`automix.rs`, `beat.rs` if needed, `engine.rs` for the
provider hook, a new `analysis.rs` if it reads better), its tests, `docs/agents/audio.md`. No app, no
index, no UI: T43 stores and schedules what this task defines. Spec: V2-D14, V2-D28 ("AutoMix" and
"2.0 features per local track").

**Read first:** `docs/agents/audio.md` (DSP/crossfade/AutoMix, the bit-perfect rule); all of
`automix.rs` (how `features`, `edges`, `ending`, `opening`, `analyze_beats`, `plan_*` and the late
beat fallback fit together) and the engine's transition path (`plan_from` and its callers: how the
tail is held back, how the head is pre-read, where ReplayGain is applied, where beat analysis runs
on its own thread).

### What to build

- **Split measure from plan.** Today a plan is made from audio. Make it two steps: *measure* a
  track's end (`EndMeasures`: audible end, trailing silence, ending kind, decline, the fade start,
  body loudness, the beat grid of the last ~30 s) and a track's start (`StartMeasures`: lead
  silence, cold open, intro length, body loudness, the beat grid of the first ~30 s), then *plan from
  measures* (`plan_from_measures(end, start, audio, settings)`). `plan_transition(tail, head,
  settings)` becomes "measure both sides live, then plan from measures", and **its results do not
  change**: every existing AutoMix test passes untouched, and new tests compare old and new plans
  on the existing fixtures.
- **Measures are taken before ReplayGain**, in units that do not depend on the gain (levels in
  dBFS of the un-gained audio, times in seconds, not frames at one rate); the plan applies each
  side's gain to the levels at plan time. Say exactly which numbers are gain-relative.
- **Stored measures in the engine.** An injected provider (a trait the engine holds, e.g.
  `MeasureSource::measures(track: &TrackRef) -> Option<StoredMeasures>`, set by the app; `None`
  by default) is asked at transition time for the outgoing track's end and the incoming track's
  start. A side that has stored measures skips its live measuring (and its live beat analysis); a
  side without uses today's live path; with nothing stored the path is exactly today's. The audio
  for the crossfade itself still comes from the held-back tail and the pre-read head. The report
  (`TransitionReport`) says which sides were stored.
- **The track analysis.** `analyze_track(source) -> TrackAnalysis`: one pass over a whole decoded
  track as a **reduced-rate mono downmix** (state the rate; the edge measures and beat grids must
  stay close to the live ones, see below), producing: both ends' measures (above), a whole-track
  tempo estimate with its confidence, a coarse energy curve (RMS per ~2 s), and brightness /
  low-end balance (two numbers, define them). It takes the audio from an iterator or callback of
  sample blocks, not a whole buffer, so T43 can feed a decoder without holding the track in memory
  (~10–20 MB transient per track at most, V2-D28); it can be cancelled between blocks.
- **The stored form.** `TrackAnalysis` serializes to compact JSON (serde) with an
  `ANALYSIS_VERSION` constant that T43 stores beside it; a field added later bumps the version.
  Floats rounded to what the planner needs. Document every field's unit.
- **Agreement.** A test runs `analyze_track` and the live measuring on the same audio (fixtures:
  a fade-out, a hard stop, a cold open, a slow intro, a beat-steady track) and checks stored ≈
  live within stated tolerances, and that **the planned transition is the same style with the same
  reason** (and overlap/trim within a stated tolerance) whether each side was stored or live.
- **Nothing changes for TIDAL**: TIDAL tracks are always live (the provider answers `None` for
  them; caching TIDAL features is 2.x). DSP identity and bit-perfect rules are untouched (this
  task changes how transitions are planned, not the samples outside a transition).

### Tests

Old plan = new plan on every existing fixture and setting; measures independent of ReplayGain
(the same audio at two gains gives the same stored measures and the same plan once each side's gain
is applied); the provider: stored end + live start, live end + stored start, both stored, neither
(identical to today); a provider that panics or answers garbage falls back to live (decide and
test); `analyze_track` on each fixture (fields, units, cancellation, bounded memory: it never
buffers the whole track); the JSON round trip and the version; stored ≈ live (above).

### Gates

`cargo metadata --locked`, `cargo fmt --all -- --check`, `cargo test --workspace --no-fail-fast`,
`cargo clippy --workspace --all-targets -- -D warnings` (and the app crate's test and clippy with
`--features release-identity`).

---

## T44 — rule-based local mixes (local + app)

**Scope:** `crates/oxitide-local/` (an `added_at` per location through the index schema's migration
path, set by the scanner; the reads the shelves need), `crates/oxitide-app/` (a `mixes/` module: the
shelf rules over the index and history, the commands, `remote/rpc.rs` classification),
`ui/src/lib/api.ts` (DTO mirrors and `api.*` only; **no UI**, T45 builds it),
`docs/agents/app-shell.md`. Not `oxitide-audio` (T42 runs in parallel). Spec: V2-D15 (rule-based
shelves), V2-D11 (Home shelves), V2-D23 (the app asks a source by ref, never its tables).

**Read first:** V2-D15; `oxitide-local`'s index (`schema.rs`, `read.rs`, `write.rs`, the scanner's
location upsert) and how `local.db` migrates (`db/mod.rs` `Migration`: it is a rebuildable cache,
V2-D6); `history.rs` (`HistoryStore`, `play_counts`, the record fields and the cap); `sources/local.rs`
(the reads the app makes through the source); the M5 plan's "As landed (T39)" (a read-only pass on
its own connection, the debounced recompute pattern) and "(T34)" (playlist snapshots: a mix is
played, and can be saved as an OxiTide playlist, with the same `QueueItem` snapshots).

### What to build

- **Added time.** Each location gets `added_at` (Unix seconds): the file's **creation time** where
  the filesystem has one, else its modification time, read by the scanner when it first indexes the
  location and kept on later scans (a rescan or a tag write never changes it; a moved file found by
  its audio key keeps its track's earliest `added_at`). Existing rows are filled on the next scan.
  Through `local.db`'s migration path.
- **Shelves** (one `mixes/rules.rs` function per rule, each a pure function over plain inputs so it
  is testable without a database): *Recently added* (newest `added_at` first, albums grouped),
  *On repeat* (most completed plays in the last 30 days), *Rediscover* (played often before, not in
  the last 60 days), *Never played* (in the library, no history record), *Genre* mixes (one per genre
  with enough tracks; genres as the index splits them, V2-D29), *Decade* mixes (from `year`), and
  *More from this artist* (seeded by an artist ref: its tracks the user has played least). State the
  thresholds (minimum tracks for a shelf to show, mix length) and make them constants. Local tracks
  only: history records of TIDAL tracks are ignored by these rules. Dangling history refs (tracks no
  longer in the index) are skipped.
- **Stable, not frozen:** a mix's order is deterministic for a day (seeded by the date and the mix
  id), so reopening it today shows the same order and tomorrow's differs; the seed is never sent
  anywhere.
- **Commands** (async, blocking work off tokio workers, reads on their own connection like T39's
  pass): `local_mixes() -> Vec<MixShelfDto>` (each: `id` — a stable string such as `recent`,
  `genre:<normalised genre>`, `decade:1990`; a `kind`; its title parts as data, never a built
  sentence — the UI words it; the track count; up to four distinct cover `ArtRef`s) and
  `local_mix(id, page) -> { mix, items: QueueItem-shaped rows, total }` (200 a page, like the
  `library_*` reads; rows built the way the Local lists build them, so play paths, availability and
  content blocking work unchanged), plus `local_artist_mix(artist_ref)`. Cached and recomputed with
  the same debounce pattern as T39's tag health after scans and after history grows (a finished play
  of a local track), not on every read. Classify each command for the phone remote: the reads are
  `ALLOWLIST` (the phone can browse and play mixes like `library_*`), anything else `NOT_EXPOSED`.
- **Empty and off:** with Local off or not set up, `local_mixes` is empty; a shelf below its
  minimum is left out, not shown empty.
- **api.ts:** the DTO mirrors, `api.localMixes`, `api.localMix`, `api.localArtistMix`, and the change
  event if you add one, so T45 only builds UI.

### Tests

Each rule as a pure function on hand-built inputs (ordering, thresholds, the 30/60-day windows
around a fixed "now", TIDAL records ignored, dangling refs skipped, ties); the daily seed (same day
same order, next day different, deterministic in tests); `added_at` (set from creation time, kept on
rescan and tag write, filled for existing rows, the earliest kept for a moved file); the commands on
a fixture index and history (paging, Local off, a shelf under its minimum left out); the recompute
debounce; the remote classification test.

### Gates

`cargo metadata --locked`, `cargo fmt --all -- --check`, `cargo test --workspace --no-fail-fast`,
`cargo clippy --workspace --all-targets -- -D warnings` (and the app crate's with
`--features release-identity`), `npm --prefix ui run check`, `npm --prefix ui test`.

---

## Wave 2–3 outlines

- **T43 local + app + ui — the analysis job (V2-D14, V2-D28):** one background thread at the lowest
  OS priority, one track at a time, decoding to T42's reduced-rate mono and calling
  `analyze_track`; order: upcoming queue tracks → recently added → the rest; yields during scans,
  track starts/seeks and live AutoMix analysis; skips files on the volume the current track plays
  from while playing; pauses on battery (laptops); forced off under `OXITIDE_PERF_SCENARIO`. Stores
  `analysis (track_id, version, features)` on the index's writer; re-analyses on a version bump (a
  tag-only edit keeps the audio key and so the analysis). Implements T42's provider from the index
  for the engine. Settings → Sources → Local: *Analyse library* (on), *Pause analysis while playing*
  (off), progress ("Analysed N of M"), the costs in the help text. The perf scenario S16 (playback
  during analysis: no underruns, S4 advance gaps unchanged, `long_task_max_ms` ≤ 100) added to
  `scripts/perf` per `docs/agents/perf.md`; running it is the owner's.
- **T45 ui — the combined Home and the mix page (V2-D11, V2-D15):** `home` leaves `TIDAL_ROUTES`:
  Home shows personal shelves from every enabled source (Local's mix shelves from T44; TIDAL's
  personal rows when signed in), TIDAL editorial rows labelled and last; with TIDAL off or signed out
  it is Local's shelves only, and the start route for a Local default source becomes Home. A
  `local-mix` route: header, Play, Shuffle, rows (availability, content filters as the Local lists),
  *Save as playlist* (an OxiTide playlist from the rows' snapshots), paging; *More from this artist*
  on a local artist page. Phone remote: the mix shelves under Library (T44's reads are allowlisted).
- **T46 app + ui — feature-based mixes (V2-D15):** "Similar vibe" from a seed track (distance over
  tempo, energy curve shape, brightness / low-end; only analysed tracks; the seed's row menu
  entry), and flow-ordered mixes (a mix reordered so consecutive tracks suit AutoMix: tempo and
  energy continuity, ending/opening kinds). Shelves on Home when enough tracks are analysed; a
  shelf explains itself while analysis is still running.
