# V2 M6: audio analysis, AutoMix stored features, local mixes (plan)

- **Date:** 2026-11-24
- **Status:** Code complete; owner smokes open. Waves 1 and 2 landed on the integration branch (T42, T44, T43, T45:
  2026-11-25); wave 3 (T46, T47) landed 2026-11-27, and T48 the same day; T49–T51 on 2026-11-27, T52 on 2026-11-28
  (with the Linux-only clippy warnings fixed). Open: the smokes in `notes/2026-11-28-v2-m6-smoke.md` (S16 included);
  Linux waits for `notes/2026-11-27-linux-native-v2-checks.md`. The T45 1 question is answered (2026-12-05, below).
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
- **As landed (T42), 2026-11-25** (all in `oxitide-audio`; guide: `docs/agents/audio.md`, "AutoMix
  measures and the track analysis"):
  - **API.**
    - `analysis::analyze_track(rate: u32, channels: usize, blocks: impl IntoIterator<Item =
      impl AsRef<[f32]>>, cancel: &AtomicBool) -> Result<TrackAnalysis, AnalysisError>`. The
      errors are `Cancelled`, `TooShort` (under `MIN_TRACK_S` = 3 s) and `BadFormat`.
    - There is also a push form: `TrackAnalyzer::new(rate, channels)?`, then `.push(&[f32])` or
      `.push_pcm(&PcmBuffer)`, then `.finish()`. Dropping it cancels.
    - Input: interleaved `f32` in −1..1, **exactly the frames playback decodes**: `local::open`'s
      decoder from frame 0, gapless on, no ReplayGain, no DSP. A different decode shifts every
      end-anchored position. `local` is crate-private, so T43 calls **`analysis::analyze_file(path,
      cancel) -> Result<TrackAnalysis, FileAnalysisError>`**. It is blocking (run it on the job's
      own thread), decodes through that same path, checks `cancel` before every decoded buffer,
      and reports `Analysis(…)` or `File(Error::File(…))` as playback words it.
    - `TrackAnalysis::{to_json, from_json, measures}`. `from_json` refuses anything that fails
      `StoredMeasures::is_valid`. `ANALYSIS_VERSION = 1`.
    - The provider is `analysis::MeasureSource { fn measures(&self, track: &TrackRef) ->
      Option<Arc<StoredMeasures>> }`, where `StoredMeasures` is `{ duration_s, end, start }`. The
      app sets it with `Engine::set_measure_source(Some(Arc<dyn MeasureSource>))` and answers
      `None` for TIDAL.
    - The engine asks it only with AutoMix on, **on the playback worker at the transition**. It
      must answer from memory or a quick indexed read (budget: well under the ~200 ms device
      ring), never wait on a scan or writer. T43 should keep the upcoming tracks' measures cached.
    - A panic is caught, and an invalid answer is dropped; either way that side is live.
    - Planner: `automix::plan_from_measures(end: Option<Gained<EndMeasures>>, start:
      Option<Gained<StartMeasures>>, tail, head, settings)`, where `Gained { measures, gain_db }`.
      `render_from_measures` renders the same. `TransitionReport` gains `stored_end` and
      `stored_start` (serde default false); T43 should mirror them in `api.ts`.
  - **JSON shape** (units; "gain-relative" means dB of the un-gained audio, with the side's
    ReplayGain added at plan time):
    - `duration_s`.
    - `end`:
      - `summary` (or null): `ending` (`hard_stop`, `ring_out`, `fade_out` or `sparse`),
        `trailing_silence_s`, `decline_s`, `fade_start_s` (s before the end), `body_db`
        (gain-relative). It describes a 20 s tail at 0 dB, for mixes and readouts; the planner
        re-derives it over its own tail.
      - `silence_ms`: 61 entries, one per playback gain from −30 to +30 dB. Each is the ms of
        silence after the last frame whose peak crosses −54 dBFS at that gain, or null for
        nothing audible.
      - `levels`: `from_s` (s before the end where block 0 starts), `block_s` (0.05 s:
        `floor(rate × 0.05)` frames) and `db10` (base64 of LE `i16`, tenths of a dB of each 50 ms
        block's all-channel mean power, gain-relative, floor −1200). It covers the last 30 s.
      - `grid` (or null): `bpm`, `period_s`, `first_s` (s from the window start), `strength[]`
        (one per beat) and `confidence` (0..1). Beat `i` is at `first_s + i × period_s`.
      - `grid_from_s`: s before the end where the 30 s grid window starts.
    - `start`: `summary` (`lead_silence_s`, `cold_open`, `intro_s`, `body_db`), `silence_ms`
      (ms to the first audible frame), `levels` (`from_s` = 0, the first 30 s) and `grid` (window
      from the track start).
    - `tempo` (or null): `{bpm, confidence}`, over the first 20 min.
    - `energy_db[]`: RMS per 2 s from the start, dBFS of the un-gained audio, 0.1 dB.
    - `brightness_hz`: the power-weighted spectral centroid of the downmix between 20 Hz and
      5 kHz. Gain-independent; 0 when silent.
    - `low_end_db`: the power under 150 Hz relative to 20 Hz–5 kHz. Gain-independent, ≤ 0,
      floored at −60.
    - Size: under 8 KB (tested on a 40 s beat-steady track; the level curves and silence edges
      are fixed-size, so length adds only the energy curve, ~5 bytes per 2 s).
  - **Rates.** Beats and spectrum run on a box-decimated mono downmix at `rate / floor(rate /
    11025)`, automix's own rule: 11 025 Hz for 44.1, 88.2 and 176.4 kHz; 12 000 Hz for 48, 96 and
    192 kHz. Levels and silence peaks come from the full-rate samples, all channels.
  - **Memory.** While it streams, the analyzer keeps the first and last 30 s of that downmix (f32),
    2 × 600 level blocks and the onset flux (two f32 per 64-sample hop, capped at 20 min). That is
    a few MB at 44.1 kHz and flat past the cap; the 21-minute test checks the retained state stays
    under 20 MB and stops growing. `finish()` briefly adds f64 copies of the two 30 s windows and
    the flux, plus the tempo DP: the same order of size, **not measured**.
  - **Tolerances** (stored vs live on the same audio): positions 60 ms (half a 50 ms block of
    alignment, plus rounding); levels 0.3 dB; Blend's ride 1 dB. Percussive block levels move
    ~0.5 dB with alignment, and the ride switches on at −0.5 dB. The engine uses a stored end only
    when the tail ends within **0.5 s** of the stored `duration_s`.
    - Tested to give the same style, reason, kind and beat count on fade-out, long fade, hard
      stop, sparse, cold open, slow intro, continuous and beat-steady fixtures, with either or
      both sides stored, through the JSON. Also tested: a faded beat into a late-starting one
      (the stored end window takes in the fade and silence, the start grid is re-timed from the
      trimmed lead; it does beat-match), and one-sided and inverted stereo (levels and silence
      agree because they are read at full rate on all channels).
    - Gains: the ReplayGain tests cover level-driven plans at three gain pairs on a fade that
      crosses the silence threshold, and beat-matched plans at two pairs. Grids, tempo and
      confidence are taken from the un-gained audio and **not corrected for gain**: the onset
      envelope's log compression makes them only nearly gain-independent.
    - **Not guaranteed at a rule's threshold** (0.75 s, 4 s, 6 s, 2 s, 0.15 s, confidence 0.35,
      the beat-drift and span caps). A test pins a pair at the drift cap (128 into 127 BPM), where
      live and stored may pick 16 or 8 beats; both beat-match, aligned within 20 ms.
  - **Decided against the brief.**
    - (1) "Measure, then plan" is per question, not one struct. Live answers stay window-dependent
      (the opening's blocks align at the trimmed lead; Blend's beat window ends at the fade), and
      only that keeps today's plans bit-identical. So `plan_transition` is "plan from measures
      with both sides live", and `EndMeasures` / `StartMeasures` carry a level curve and silence
      edges that the planner re-windows.
    - (2) The analysis is not purely the reduced-rate mono. A mono downmix under-reads wide
      stereo by up to ~3 dB, and box decimation lowers peaks, so levels and silence come from the
      full-rate samples. `analyze_track` takes the decoder's native blocks and downmixes
      internally; T43 does not downmix.
    - (3) The overlap level of Blend's ride is still read from the tail audio being mixed. That
      audio is present and gained, so it is not a stored measure.
    - (4) A stored start is used only with a pre-read head, as live is, so the no-head path is
      unchanged.
    - (5) Both sides stored plans a beat-matched transition synchronously: there is no thread and
      no late fallback.
    - (6) The engine's planning clips keep their ReplayGain and clamp, as before. Stored levels
      ignore the clamp, which only matters for a positive gain that clips.
  - **Untested.**
    - A failed local file's tail falling back to live: the guard is in place, with no test.
    - `analyze_file` on anything but a synthesized 8 kHz WAV (the other codecs decode through the
      same path, and playback's own tests cover it).
    - Real music; the agreement fixtures are synthesized.
    - Rates other than 44.1 kHz in the agreement tests (the 8 kHz memory test aside).
    - The provider's latency on the worker, which is T43's.
- **As landed (T44), 2026-11-25:** `oxitide-local` (`index/schema.rs` version 3, `index/write.rs` `note_added`, `scan/`,
  `mixes.rs`), `oxitide-app/src/mixes/` (`rules.rs`, `service.rs`, `mod.rs`), commands in `commands.rs`, mirrors in
  `ui/src/lib/api.ts`, notes in `docs/agents/app-shell.md` ("Local mixes"). For **T45** (UI only, no backend left):
  - **Commands** (async, snake_case DTOs, all in the phone's `ALLOWLIST`): `api.localMixes()` → `LocalMixShelf[]`;
    `api.localMix(id, page)` and `api.localArtistMix(artistRef, page)` → `LocalMixPage { mix: LocalMixShelf, items:
    Paged<TrackSummary> }` (page limit clamped 1..=200). `items` are the rows `libraryTracks` returns, so the same
    `TrackSummary → QueueItem` helper, `available`, and content blocking apply; play a mix with the rows of all its
    pages (a mix is at most 100 tracks, so two pages of 100 or one of 200).
  - **`LocalMixShelf`**: `id`, `kind`, `parts`, `track_count` (the tracks the mix plays, ≤ 100, equal to its page's
    `total`), `covers` (≤ 4 distinct local `ArtRef`s in track order). **Ids and kinds, in Home's order:** `recent`
    (`recent`), `on_repeat`, `rediscover`, `never_played`, `decade:<first year>` (`decade`, newest first),
    `genre:<normalised genre>` (`genre`, largest first, ≤ 12). `artist:<local artist id>` (`artist`) is never listed:
    ask it with `localArtistMix` (or `localMix("artist:<id>")`). The id of a listed shelf is stable for the same mix
    but a genre or decade shelf disappears below 25 tracks, so a page may refuse an id that was listed (the error is
    `that mix is not in the library any more`): refresh the shelves.
  - **Title parts (data, the UI words the sentence):** `parts.genre` (string, the commonest spelling), `parts.decade`
    (number, `1990`), `parts.artist` (`{ref, name}`; `name` is `""` for an artist with no mix). `recent`, `on_repeat`,
    `rediscover` and `never_played` have no parts (the kind is the title). Needs i18n keys for the seven kinds.
  - **Thresholds (constants in `mixes/rules.rs`):** mix length 100; shelf minimum 10 tracks (recent, on repeat,
    rediscover, never played); genre and decade minimum 25 tracks, ≤ 12 genre shelves; on repeat = ≥ 2 completed plays
    in the last 30 days; rediscover = ≥ 3 plays and the last older than 60 days; artist mix needs ≥ 3 tracks, else an
    empty page (`mix.track_count` 0, not an error). Recently added has no time window: the newest 100 tracks by whole
    albums.
  - **Order:** recent = newest first, albums together; the rest = a seeded shuffle of the UTC day and the mix id (same
    all day, another tomorrow); artist = least played first. The seed is never sent anywhere.
  - **Event:** `local_mixes_changed` (no payload; `LOCAL_MIXES_CHANGED_EVENT`), sent when the shelves changed after a
    scan, a finished local play, a cleared history, or the day rolling over on a read. Not forwarded to the phone.
  - **Remote:** `local_mixes`, `local_mix` (`{id, page}`), `local_artist_mix` (`{artistRef, page}`) in `ALLOWLIST`;
    nothing in this task is `NOT_EXPOSED` (there is no write).
  - **Decided against the brief:** (1) `local_mix` rows are `TrackSummary` (what the Local lists return), not a new
    `QueueItem` row type: `QueueItem` has no `available` or `explicit`, and the existing UI converts a Local list's rows
    to queue items. (2) The added-time memory is a second table, `track_added`, beside `locations.added_at`: a moved
    non-FLAC file is keyed after the scan removed its old track, so a per-location value alone cannot keep the earliest.
    (3) Day = UTC day (no timezone source in the app); a mix reshuffles at 00:00 UTC. (4) The artist mix is also
    `localMix("artist:<id>")`. (5) Unavailable (drive away) tracks stay in mixes and read `available: false`, so the
    shelves do not flicker when a drive is unplugged. (6) "Played" = a history record exists (30 s listened), completed
    or not; History capped at `history.max_entries`, so "never played" means never in the retained log.
  - **Untested:** the real `LocalMixHost` (needs an `AppHandle`: the tests use a host over the same index reads), the
    event reaching a window, the history observer wired in `open_at_startup`, and a library of tens of thousands of
    tracks (no timing was taken; a pass is one bulk read plus in-memory rules).
- **As landed (T45), 2026-11-25:** `ui/` only, no Rust. Files: `lib/homeCompose.ts` (+test), `lib/mixTitle.ts`,
  `lib/localMixes.ts`, `lib/components/{LocalMixShelf,MixMosaic}.svelte`, `views/LocalMix.svelte`, `views/Home.svelte`,
  `views/LocalArtist.svelte`, `lib/{sourceGate,nav.svelte,titles,viewData,playlists.svelte,RoutedPage}`,
  `lib/components/PlaylistPicker.svelte`, `remote/` (routes, api, convert, `mixTitle.ts`, `pages/LocalMix{,es}.svelte`,
  Library, App), locales (17 app keys, 9 remote keys, machine drafts via `apply-draft.mjs`), `ui/design/DESIGN.md` §2.14,
  `docs/agents/ui.md`. For **T46**:
  - **Where shelves plug into Home.** `lib/homeCompose.ts` `composeHome` returns the ordered `HomeBlock`s; `Home.svelte`
    renders them in one `{#each}` (`local-shelves`, `tidal-personal`, `tidal-invite`, `tidal-editorial`, `local-empty`).
    A feature shelf (similar vibe, flow mixes) is one more block kind, or more `LocalMixShelf` DTOs in the `fresh` /
    `more` parts if `local_mixes` lists them: add the kind to `LocalMixKind` and `mixTitle` (a literal-key `switch`, so
    `tsc` flags the missing case) and the card works unchanged. "Shelves explain themselves while analysing" is a new
    block (or `local-empty`-style row) placed by `composeHome`; test it there as a pure function.
  - **Reuse.** The card is `lib/components/LocalMixShelf.svelte` (props `shelf`, `onopen`, `onplay`; the DTO of the same
    name is aliased `MixDto` inside). Its cover is `MixMosaic.svelte` (`covers`, `size`, `label`). The page is
    `views/LocalMix.svelte` (route `{ name: "local-mix", id }`; any `id` the backend accepts works, so a feature mix with
    its own id needs no UI route work). Shelves are read through `localMixesSource()` (`lib/viewData.ts`, key
    `LOCAL_MIXES_KEY`); `playMix`, `mixOrigin`, `isMixGone`, `loadMixRows` are in `lib/localMixes.ts`. The row-menu entry
    for "Similar vibe" belongs in `lib/rowActions.ts` / `menus.ts` (not touched).
  - **TIDAL personal / editorial signal.** `PageSection.kind` (TIDAL's module type, e.g. `MIX_LIST`) **and** the items'
    `item_type` (`MIX` / `MIX_LIST`, `shapeForItemType === "mix"`) must both say mix: a section whose `kind` contains
    `MIX` and whose majority of items are mixes is personal (TIDAL builds those per account); everything else, including
    an empty or unknown `kind`, is editorial. Never a title. Personal rows of `getHome` show (at most 2) after the
    existing personal shelves, minus items "Made for you" already shows; editorial rows keep their cap of 4 after the
    split.
  - **Decided against the brief.**
    - (1) `RoutedPage.svelte`, `viewData.ts`, `playlists.svelte.ts` and `PlaylistPicker.svelte` are outside the scope list
      and were touched: `RoutedPage` is the only route switch (and passes `tidalSignedIn` to Home); `viewData` holds the
      shelves' cache source; the create dialog had no way to start from a name, so `openCreateOxitide(rows, { name })` and
      `PlaylistActions.initialName` were added (an empty field is seeded, the user edits it).
    - (2) Home's reveal now also waits on TIDAL's own home rows (they feed the personal block, and a late arrival would
      push rows down); the editorial part still shows its own spinner and error state.
    - (3) `startRouteFor` ignores its argument (always Home), so a Local-default user lands on Home, whose empty state
      links to the Local albums.
    - (4) "Sign in" on the invitation row opens Settings (`{ name: "settings" }`), which opens on its first tab,
      Sources, where TIDAL's card has the sign-in form. The route names no card, so nothing scrolls to TIDAL's card
      or focuses its button (it can sit below Local's card when the window is narrow or Local is first).
    - (5) Local counts as "on" for `ready` and `unavailable` (the phone's `localBrowsable` rule); an unreadable source
      list is treated as TIDAL-only, as before sources existed.
    - (6) The mix card is its own component, not a `MediaCard`: `MediaCard`'s targets are album/playlist/mix-by-TIDAL-id.
      It copies the carousel card's box, hover and play button and carries `.media` so the carousel's step works.
    - (7) The artist mix opens by the id `localArtistMix` answers (`page.mix.id`), asked with a one-row page after the
      artist page shows; a failure hides the button.
    - (8) The phone's mix tile shows the first cover (no mosaic), and its mix ids are bounded strings (256), not tokens.
    - (9) "See all" / "Open feed" literals on Home moved to `t()` (`search.seeAll`, `home.openFeed`).
    - (10) Review fix (8bef04e1): the source list answers an IPC round trip after the window opens, so a first Home
      could mount before it and read the empty list as TIDAL-only (asking a switched-off TIDAL, asking TIDAL twice
      when Local turned on, revealing and then falling back to the spinner). Home now asks no source and keeps its
      spinner until the list answers or the 2.5 s cap passes; each source has its own ask effect, the cap timer runs
      once from mount. A TIDAL-only user signed out now gets Home with the invitation row, not the sign-in page
      (the brief's "Home never turns into TIDAL's sign-in" over "Local off: today's Home"; owner question).
  - **Untested.** Real TIDAL home module types (the classification is tested on fixtures, and the live types of
    TIDAL's personal rows are unverified); a real window (layout of the mosaic, the compact rows, the carousel step,
    forced colours, Rack, Linux); the `local_mixes_changed` event through a real Tauri window (the test fires a mocked
    listener); Save as playlist through the real backend (the test checks the dialog's call and the snapshots through the
    actions double); the phone page on a real phone; translations are machine drafts.
- **As landed (T46), 2026-11-26:** `oxitide-local` (`analysis.rs` `for_each_stored`), `oxitide-app/src/mixes/`
  (`features.rs`, `flow.rs`, `sound.rs`, `clock.rs`, new; `rules.rs` `day_of`, `service.rs`, `mod.rs`), `config.rs`,
  `commands.rs` / `main.rs`, `remote/rpc.rs`, `sources/local.rs` (`LocalMixHost`), `Cargo.toml` (one `windows`
  feature), `ui/src/lib/api.ts` (mirrors only), `docs/agents/app-shell.md` ("Feature-based mixes"). For **T48**:
  - **Commands.** The async reads are in the phone's `ALLOWLIST`; no new event.
    - `api.localSoundMixes()` → `LocalSoundMixes { shelves: LocalSoundMixShelf[], analysed, needed }`. `analysed` is the
      current-version analyses **now** (not the count the shelves were made with); `needed` is 100. `shelves` is empty
      while fewer than 100 tracks of the library are analysed, and with Local off (`analysed` 0). Re-read it on
      `local_analysis_changed` (it recomputes itself once the count moved 25 or crossed 100, waiting up to 10 s for
      that pass) and on `local_mixes_changed`.
    - `api.localSimilarMix(trackRef, page)` → `LocalSoundMixPage` (the same as `localMix("similar:<id>")`). A non-local
      ref is refused; a seed no longer in the library is `that mix is not in the library any more`.
    - `api.localMix(id, page, order?)`: `order` is `"mix"` (the default; left out of the call when not given, so T45's
      calls are unchanged) or `"flow"`: the whole mix flow-ordered, then paged, stable across pages and re-reads the same
      day. A `similar` or `flow` mix is already in flow order, so both orders page it the same. The remote's `local_mix`
      takes `order` too (optional); `ui/src/remote/api.ts` was **not** changed.
    - `api.localMixesDayStart(hour)` (0–23; a sync config writer, `SYNC_COMMANDS`, `NOT_EXPOSED`): saves, then a pass
      re-makes the shelves for the day as it now falls and **always** sends `local_mixes_changed`. 24 and up are refused.
      Config: `Config.local.mixes_day_start_hour` (default 4).
  - **DTOs** (snake_case). `LocalMixPage` gains `reason: null | "seed_not_analysed" | "too_few" | "analysis_off"`
    (always sent; optional in `api.ts` so older literals type). `seed_not_analysed`: the seed has no analysis and
    *Analyse library* is on; `analysis_off`: the same with it off; `too_few`: under 10 tracks within the distance cap.
    An empty similar page has `mix.track_count` 0, empty `items` and `covers`, and still its `parts.track`. T45's gone
    rule (`track_count == 0`) stays right for a null reason (an artist mix with too few tracks is still null).
  - **Kinds, ids, parts** (`LocalSoundMixKind`, kept out of `LocalMixKind` for T48 to merge):
    - `similar`, id `similar:<local track id>`, parts `{ track: { ref, title, artist } }` (`artist` is the summary's
      one-line display string; both strings are empty if the row could not be read). Home lists at most 2, best seed
      first.
    - `flow`, ids `flow:calm`, `flow:steady`, `flow:lively` (in Home's order), parts `{ band }`. A band not listed
      today is refused like a gone genre.
    - `shelves` order: the similar shelves, then the flow ones. `track_count` ≤ 50, `covers` ≤ 4.
  - **Thresholds and weights** (constants in `features.rs`, `flow.rs`, `sound.rs`):
    - Features: tempo only at confidence ≥ 0.35 (T42's floor); energy blocks floored at −60 dB; level = their mean;
      shape = 16 points (each the mean of its share of the blocks) minus their mean; brightness = `ln(max(Hz, 20))`.
    - Distance: each term over the library's standard deviation (tempo: the RMS folded distance to the circular mean of
      `log2(bpm) mod 1`; shape: pooled over all points; a spread under 1e-6 compares unscaled); weights tempo 1.0,
      level 1.0, shape 0.5, brightness 1.0, low end 0.75; the root of the weighted mean of squares over the terms both
      tracks have. Tempo is octave-folded and drops out when either side has none.
    - Similar: cap 1.0 (two random tracks are about 1.4 apart), ≤ 50 tracks with the seed, ≤ 2 per album, ≤ 4 per
      credited artist (the seed counts), ≥ 10 neighbours. Home's seeds: completed plays in the last 14 days, most first,
      ties by the day's shuffle of `"similar"`, one per first credited artist; a seed whose mix is empty is passed over
      (at most 8 tried).
    - Flow bands: score = the mean of the level's and `log2(bpm)`'s z-scores (the level's alone without a tempo; the
      tempo is **not** folded here, a faster track is livelier), sorted, cut at positions n/3 and 2n/3 (the library's
      own terciles, so a quiet library still gets three bands). A band under 25 is left out; with ≥ 100 analysed every
      band has ≥ 33, so in practice all three show. Each mix: ≤ 50 by the day's shuffle of `flow:<band>`, flow-ordered
      from the first pick.
    - Flow cost: folded octaves / 0.1 (weight 1); |end `body_db` − start `body_db`| / 6 dB (weight 1), **un-gained**
      (ReplayGain is a playback setting, off by default, and the order must not move when it is toggled; many files
      have no gain tags); plus `KIND_COST` (rows hard stop, ring-out, fade, long fade = `decline_s` ≥ 8 s, sparse;
      columns cold open, plain, long intro = `intro_s + lead_silence_s` ≥ 8 s): `[0, .25, .75] [.25, 0, .25]
      [.5, 0, .5] [.75, .25, 1.5] [.5, 0, .5]`; 0.25 when a side has no summary. Order: greedy from the first analysed
      track (ties to the earlier input), then 2-opt with asymmetric deltas, ≤ 50 passes; unanalysed tracks last.
  - **Day boundary.** `rules::day_of(now, utc_offset_s, start_hour)` = floor((now + offset − hour × 3600) / 86400): the
    date of the local wall clock `hour` hours earlier, with the offset in force at `now`. A DST day is 23 or 25 hours
    long; the tests pin a spring and an autumn change in Central Europe, an hour inside the skipped hour (the day then
    starts at 03:00) and step every 15 minutes through them. The offset is the OS's (`mixes/clock.rs`).
  - **Decided against the brief.**
    - (1) `oxitide-local` got `analysis::for_each_stored`: `stored` binds one SQL variable per id (past SQLite's limit
      on a large library) and holds every row's JSON at once.
    - (2) `sources/local.rs` (`LocalMixHost`) and `Cargo.toml` are outside the scope list. The host is where the app's
      mix reads live (five new methods: the analyses, the analysed count, *Analyse library*, the offset, the hour). The
      offset needs `Win32_System_Time` on the existing `windows` dependency (no new crate; Linux uses `libc`).
    - (3) The similarity leaves out the ends (`ending`, the opening): they say how a track starts and stops, not what it
      sounds like. The flow order uses them.
    - (4) `day_of` takes the offset at `now` and subtracts the hour on the wall clock: "the date of now − hour" read as
      an instant would start the day an hour late after a spring change.
    - (5) "Each shown only when its mix reaches 10 tracks": a Home similar shelf shows when its mix is not empty (≥ 10
      neighbours, so ≥ 11 tracks), the page's own rule; a seed that fails is passed over for the next.
    - (6) `local_mixes_day_start` does not recompute on the main thread: it asks the mixes thread for a pass, and that
      pass always sends the event.
    - (7) `LocalMixPage.reason` is optional in `api.ts` (the backend always sends it), so T45's fixtures still type.
    - (8) A flow page of a `similar` or `flow` mix is the mix's own order (already flow): re-ordering cannot move it.
  - **Untested.** Real music and real libraries (the fixtures are synthesized; no timing on 10,000 analyses: a pass
    parses every row, about 5–8 KB each); the real `LocalMixHost` (the tests use a host over the same index reads, so
    its config reads of the hour and *Analyse library* are not exercised); the OS offset beyond "a whole quarter-hour
    within ±14 h" on this Windows machine (the Linux `localtime_r` path was not compiled here); the event reaching a
    window; the phone's `local_mix` with `order` end to end (the parse test covers its params).
- **As landed (T47), 2026-11-26:** guides: `docs/agents/{app-shell,audio,perf,ui}.md`, `ui/design/DESIGN.md` §2.14 and
  §2.15.
  - **Files.** `oxitide-local`: `volume/{mod,windows,linux}.rs` (`DriveClass`), `analysis.rs` (+tests,
    `due_by_volume`). `oxitide-audio`: `automix.rs` (the field), `engine.rs`. `oxitide-app`: `analysis/` (`rules.rs`,
    `service.rs`, `mod.rs`, `testing.rs`, `service/tests.rs`), `window.rs`, `tray.rs`, `main.rs`, `remote/host.rs`,
    `sources/local.rs`, new `thread_priority.rs`, `perf.rs`, `commands.rs` (the perf subscriber), `Cargo.toml` (the
    `Wdk_System_Threading` feature of the `windows` dependency; no new crate). `ui/`: `api.ts`, `coverTint.ts`,
    `LocalMixShelf.svelte`, `LocalSourceBody.svelte`, their tests, one key in every app catalog (machine drafts).
    `scripts/perf/`: new `s16.mjs`, `drive.mjs`, `check.mjs` (+test), `budgets.json`, `run-corpus.ps1`.
  - **Drive classification** (`VolumeLookup::drive_class` → `Internal`, `External`, `Network`, `Unknown`; only
    `Internal` skips the same-drive yield, `rules::same_drive_yields`). Asked once per playing track, on an analysis
    thread, with no lock held.
    - Windows reads `GetDriveTypeW` on the volume GUID path, then `IOCTL_STORAGE_QUERY_PROPERTY`
      (`StorageDeviceProperty`: `BusType`, `RemovableMedia`) on a handle opened with no access rights, so it needs no
      elevation. Internal: a fixed disk on ATA, SATA, SCSI, SAS, RAID or NVMe. External: USB, 1394, SD, MMC, removable
      media, removable and optical drive types. Network: remote drives and iSCSI. Unknown: a failed query, virtual and
      file-backed disks, Storage Spaces, other buses.
    - Linux reads the mount table, `/sys/dev/block/<major:minor>` resolved, its `removable` flag (or its disk's) and
      `slaves/`. External: a USB, MMC or FireWire path, or `removable = 1`. Network: a network filesystem or an iSCSI
      session. A virtual device (LVM, dm-crypt, md) is internal only when every disk under it is. Unknown: no sysfs
      block entry (btrfs's anonymous device numbers, FUSE), no flag, a virtual device with no disks under it.
    - The parsing is pure (`drive_class_of`, `bus_from_raw`, `block_device` over a `Sysfs` trait) and tested on
      recorded inputs; a Windows test checks the bus numbers against the system headers. A one-off, uncommitted probe
      on this machine read two fixed volumes as internal and a removable one as external, unelevated.
  - **Away count.** `AnalysisStatus.away`: tracks due (`due_by_volume`, available or not) whose primary volume is a
    library folder's volume last seen away (`LocalSource::away_volumes`, memory). `note_volume` calls
    `drives_changed` when a folder's drive leaves or returns, which reads the count again and drops the job's own away
    list. The row shows "N tracks wait for a drive that's away" only above zero.
  - **Hold hook.** `window.rs`: `hide_main` and `show` are the only calls that hide or show the main window (close to
    tray, the tray and hotkey toggle, `show_main` for tray, single-instance relaunch and MPRIS, the first show, the
    phone's pairing request), and both report to `note_hidden`, which wakes the analysis. A test fails on `.hide()` or
    `.show()` elsewhere; the webview has no capability to hide or show. Hidden, the counts are still read and the event
    is not sent; on show one event carries the latest status, if anything changed meanwhile.
  - **S16** now has three runs (`perf.md`): `S16` (TIDAL, pinned `67231275`, `146345183`, `393610`, 254 to 289 s as
    measured from natural advances in earlier corpora; a track under 240 s fails the run), and `S16-local` /
    `S16-local-off` (the library's first three files of at least 4 min by title, job on / off). Same budgets for all
    three. A job-on run also fails when the library runs out before it ends; the job-off run fails if anything was
    analysed. Measured besides the budgets: `underrun_count`; `buffering_count` / `buffering_ms` (new app-side rows:
    the engine's `buffering` changes, after the first audio); `reader_*` and `analysis_job_*` priorities (every
    `oxitide-*` thread as the OS reports it, every 500 ms); `s16_analysed_tracks`. The engine counts no buffer level
    and no late reads.
  - **The reader's priority, before S16** (Windows 11, a debug test build, uncommitted measurement of the real job):
    `oxitide-analysis` CPU −4, I/O very low (0); `oxitide-readahead`, which reads the analysed file, CPU 0, I/O normal
    (2); the helper normal. A committed test pins that a thread started by a background-mode thread reads normal. On
    Linux it inherits the job's nice and idle I/O class. **Not changed.**
  - **Report field.** `TransitionReport.stored_length_diff_ms: Option<i32>`: stored `duration_s` minus where the tail
    ended, in ms (positive: the stored track is longer), whenever a stored end was looked at, used or not; null with
    AutoMix off, no stored end or a failed file. Also in the transition's log line and the replay's report.
    `STORED_LENGTH_TOLERANCE_S` stays 0.5.
  - **Tint.** `commonTint` (`coverTint.ts`): OKLab, straight-line distance, threshold **0.08** (about 40° of hue at
    chroma 0.12). Each colour's group is every colour within the threshold of it; the largest group wins, its colour
    is the one it formed around, a tie goes to the first cover. Unreadable covers are left out. The accent shows until
    all have answered and when none can be read; a later hover asks again for a missing one. The card uses MediaCard's
    wash (34 % / 15 %; its accent wash was 24 % / 10 %). Forced colours remove it.
  - **Decided against the brief.**
    - (1) `oxitide-local` is outside the scope list and was changed. It already queried the bus type
      (`VolumeKind`), so the strict class sits beside it instead of a second set of OS calls in the app; the away
      count needs a grouped read there too. `VolumeKind` and the folder badge are unchanged: it calls a failed query,
      a LUKS disk on USB and iSCSI "internal", which the yield must not.
    - (2) The away state comes from the folders' memory (the 15 s poll), not from a new OS query per count.
    - (3) The hook is the app's own hide and show calls, not `webview_idle`: that is Windows only and does not tell
      minimised from hidden.
    - (4) S16 gained the two `-local` runs: S16 plays TIDAL, which has no local read-ahead for the analysis's reads
      to compete with. S16's numbers no longer compare with S4's.
    - (5) The measurement is app-side (`thread_priority.rs`, `perf.rs`); the read-ahead in `oxitide-audio` is
      untouched. The report field also needed `automix.rs`.
    - (6) `coverTint` refused `local:` art, so no Local mix could have had a tint; it takes `local: true` from the mix
      card. `MediaCard` does not pass it, so local album and artist cards are unchanged.
    - (7) `MixMosaic.svelte` and `analysisStatus.svelte.ts` needed no change.
  - **Untested.**
    - The app itself: the hold with a real tray, hotkey and relaunch; the away line when a real drive is unplugged;
      the tint on real covers (the threshold is calculated, not judged by eye); forced colours.
    - Real USB hard disks, Thunderbolt and eSATA enclosures (they report an internal bus and read as internal),
      Storage Spaces, VHDs, iSCSI.
    - Linux: type-checked only, by a cross `cargo clippy --all-targets --target x86_64-unknown-linux-gnu` from Windows
      with stand-in `pkg-config`, C compiler and `ar`; nothing was linked or run (the WSL distribution here has no
      Rust or build packages). That run also shows three older Linux-only warnings in `oxitide-local`'s `tag_write`
      (two dead items in `replace.rs`, an unused import in `tests/tag_write.rs`), which `-D warnings` would fail on.
    - S16 in all three runs (the owner's): the driver was not run against an app, the pinned tracks were not fetched,
      and the sampler's own cost in a run is unmeasured. A reader thread shorter than 500 ms can be missed.
    - A track the job deferred because its drive had just left waits out its 10 min even if the drive returns sooner
      (T43's rule, unchanged).
    - Translations are machine drafts.
- **As landed (T48), 2026-11-27:** `ui/` only, no Rust; nothing was missing from the backend. Guides:
  `ui/design/DESIGN.md` (the media cards, §2.14, §2.15), `docs/agents/ui.md` ("Feature-based mixes").
  - **Files.** `lib/`: `api.ts`, `mixTitle.ts`, `localMixes.ts`, `menus.ts`, `rowActions.ts`, `homeCompose.ts`,
    `viewData.ts`, `settingsIndex.ts`, `coverTint.ts` (comment), new `throttledRead.ts` and `mixOrder.ts`.
    `lib/components/`: `MediaCard`, `PlayerBar`, `TrackTable`, `QueueRail`, `HomeHero`, `HistoryStats`,
    `settings/LocalSourceBody`. `views/`: `Home`, `LocalMix`, `History`. `remote/`: `api.ts`, `mixTitle.ts`,
    `pages/LocalMixes`, `pages/LocalMix`. Locales: 19 app and 8 phone keys, with notes, machine drafts in all 23
    languages. Tests beside them.
  - **One kind type.** `similar` and `flow` joined `LocalMixKind`, their parts `LocalMixParts`;
    `LocalSoundMixKind`, `…Parts`, `…Shelf` and `…Page` are gone (`LocalSoundMixes.shelves` is `LocalMixShelf[]`,
    `localSimilarMix` answers a `LocalMixPage`). `LocalMixPage.reason` is required.
  - **Titles** (both `mixTitle`s): "Similar to {title}", "Similar vibe" when the title is empty; "Calm flow",
    "Steady flow", "Lively flow", with notes saying these are moods of a mix, not tempo markings.
  - ***Similar vibe*** (sparkles, where Track radio sits, never disabled): every `TrackTable` row that is local
    (through `rowActions`: the Local lists, folders, search, OxiTide playlists, mixes), the now-playing menu, the
    queue rail, Home's resume tiles, and History's recent rows and top tracks. All run `openSimilarVibe`, which
    opens `local-mix` with `similar:<id>`; a surface that cannot navigate (the mini player's queue) leaves it out.
  - **Home.** "Mixes by sound" is its own carousel after Local's other shelves and before TIDAL's editorial rows
    (or the invitation), in the order sent. Instead of it: "More mixes appear as your library is analysed: N of M"
    (*Analyse library* on, `analysed < needed`); or, with it off and `analysed < needed`, a line and *Open the
    setting* (`settingsJump` to `local-analysis`); or nothing (Local off, `analysed >= needed`, not yet read).
    Re-reads through `createThrottledRead`: at most one in flight, `local_analysis_changed` at most every 5 s
    (the last event is not lost), `local_mixes_changed` at once; each invalidates the cache entry.
  - **Flow order.** A *Mix order | Flow order* segmented control left of *Save as playlist*, on every mix but
    `similar` and `flow`; the choice is kept per mix id until the app closes. The rows stay while the other order
    loads; Play, Shuffle and Save wait for it; a failed load toasts and keeps the shown order.
  - **Empty states.** From `reason`, under the mix's header (title, no count, buttons off): the brief's sentences
    for `seed_not_analysed` and `too_few`; `analysis_off` reads "This track hasn't been analysed yet. Turn on
    “Analyse library”, and its mix appears once it has." with *Open the setting*. A null reason with
    `track_count` 0, and the gone error, stay the gone state.
  - **Reshuffle hour.** *Mixes reshuffle at*, after the progress row: the 24 hours through `Intl` with
    `i18n.locale`, read from `mixes_day_start_hour`, written with `api.localMixesDayStart` (the mix reads are
    then invalidated); settings search finds it.
  - **Card tints.** `MediaCard` passes `local: true` to `coverTint` for a `local:` cover only, so every local
    card tints; TIDAL's call is unchanged. Forced colours drop the gradient as before.
  - **Phone.** The sound mixes follow the others on *Local mixes*; the mix page shows a reason under the title
    (`analysis_off` adds "on the computer"). No order switch, no row entry.
  - **Decided against the brief.**
    - (1) Outside the scope list: `TrackTable`, `QueueRail`, `HomeHero`, `HistoryStats`, `History`, `viewData`,
      `homeCompose`, `coverTint` (comment). The menu entry and Home's composition live there.
    - (2) The entry is also in the queue's, the resume tiles' and History's menus ("wherever `menus.ts` builds a
      local track's menu").
    - (3) `analysed >= needed` with no shelf shows nothing even with *Analyse library* off (turning it on is not
      what is missing).
    - (4) The "mixes appear as your library grows" line goes when a sound mix exists, and can stand beside the
      analysing row.
    - (5) Home's reveal also waits for the first sound read (cached or fetched), within its 2.5 s cap.
    - (6) The 5 s limit is for the analysis event only; `local_mixes_changed` skips it.
    - (7) *Analyse library* is read with `getConfig` when Home mounts (it changes on the Settings page only).
    - (8) *Save as playlist* saves the order shown (T45: "the mix's own order"); picking an order clears a column
      sort, which would hide it. A card's Play on Home still plays the mix order.
    - (9) An empty similar page shows no track count.
    - (10) A local card asks for its tint again when its cover changes under it (a tag edit).
    - (11) The phone leaves the sound mixes out, silently, when their read fails.
  - **Untested.** The app itself: Home's new row and lines, the switch in a narrow header, Rack, 150 % zoom and
    forced colours; the real events and the real `local_sound_mixes` (which can take up to 10 s) behind Home;
    the jump landing on the Settings row; tints on real local covers, and `analyze_cover` over a large local
    album grid; the queue's, resume tiles' and History's wiring (their menu builder and the helper are tested,
    those three components' call is not); a similar page does not re-read when its seed gets analysed (open it
    again); the phone on a real phone; translations are machine drafts.
- **As landed (T49), 2026-11-27:** no `ui/`, `commands.rs`, `main.rs` or `remote/` change; no new dependency or
  `windows` feature. Guides: `docs/agents/app-shell.md` ("Drive classes", "The seek penalty", "The same-drive rule"),
  `docs/agents/perf.md` (S16).
  - **Files.** `oxitide-local`: `volume/{mod,windows,linux}.rs` (+tests). `oxitide-app`: `analysis/rules.rs` (+tests),
    `analysis/service.rs` (the perf call), `analysis/mod.rs` (doc), `perf.rs` (+tests). `scripts/perf/`: `check.mjs`,
    `check.test.mjs`, `s16.mjs`.
  - **The class** (a variant). `DriveClass::External` is split: `ExternalDisk(SeekPenalty)` is a fixed disk on USB or
    1394, and `Removable` is removable media, SD and MMC cards (also in a USB reader), optical and removable drive types.
    `SeekPenalty` is `None`, `Incurs` or `Unknown`. A variant, not a field: the seek penalty changes the rule for an
    external disk only (an internal drive is read beside playback whatever it says, a card yields whatever it says), so
    only that disk is asked (one more IOCTL per playing track), and the `match` in `same_drive_yields` stays exhaustive.
    `VolumeKind`, `classify` and the folder badge are unchanged; `From<VolumeKind>` maps `Removable` to `Removable`.
  - **Windows.** `IOCTL_STORAGE_QUERY_PROPERTY` with `StorageDeviceSeekPenaltyProperty` (7) / `PropertyStandardQuery`
    on the same handle as the bus query, opened with no access rights: it needs nothing more (the probe below ran
    unelevated). The returned bytes are parsed by `seek_penalty_from`: `Version` and `Size` must both be 12, the
    `BOOLEAN` at offset 8 must be 0 (`None`) or 1 (`Incurs`); a failed call, fewer than 12 bytes, another version or
    size, or another `BOOLEAN` value is `Unknown`. A test checks the property id, the size and the offsets against the
    `windows` crate's headers. The query runs only for `DRIVE_FIXED` on USB or 1394 (`drive_class_of` takes it as a
    closure; a test fails if it is asked for any other class).
  - **Linux.** `BlockDevice` gains `rotational`, read beside `removable` (the device's own `queue/rotational`, else its
    parent disk's): `0` → `None`, `1` → `Incurs`; a missing or unreadable file, any other text, or a missing
    `removable` flag → `Unknown`. A USB or FireWire path is an external disk; an MMC path or `removable = 1` is removable
    first. A virtual device takes the slowest class of the disks under it (`slowness`: internal, external disk with
    none, unknown, incurs, then `Unknown`, `Removable`, `Network`), `Unknown` with none; its own `queue/rotational` is
    not read.
  - **The rule** (`same_drive_yields`, one test per case, plus the `decide`/`interrupts` table). Read beside playback:
    `Internal`; `ExternalDisk(None)` (a USB or 1394 SSD with fixed media). Yield: `ExternalDisk(Incurs)`,
    `ExternalDisk(Unknown)`, `Removable` (removable media, SD, MMC, optical), `Network`, `Unknown`. A file in flight on
    a drive read beside playback is not abandoned.
  - **S16.** The analysis's once-per-track drive lookup (`service.rs` `look_up_drive`) calls `perf::playing_drive`,
    which in a perf session writes `{"kind":"drive","track_id","class","seek_penalty","same_drive_yields","t_ms"}`
    (`class` `internal`, `external_disk`, `removable`, `network`, `unknown`, or null for a track with no volume;
    `seek_penalty` for `external_disk` only). `check.mjs` `driveMetrics`: `drive_class` and `drive_seek_penalty` (the
    distinct answers, `+` between them), `drive_tracks`, `drive_yield_tracks`. The aggregate keeps a named answer as the
    distinct values over the runs (`a | b`) and `--metrics` lists them after the numbers. No new budget. The job-on
    run's "analysed nothing" message now points at `drive_class`.
  - **Probe** (one-off, uncommitted, unelevated, this Windows 11 machine): `C:` (Samsung 970 EVO Plus, NVMe) and `D:`
    (Crucial T705, NVMe) → `Internal`; `E:` (a WD Blue M.2 SATA SSD, `WDS100T2B0B`, in a USB enclosure, which
    `Get-PhysicalDisk` calls USB / SSD) → `ExternalDisk(None)`, so it is now read beside playback. The internal disks'
    seek penalty is not asked, so it was not read.
  - **Decided against the brief.**
    - (1) `analysis/service.rs` and `analysis/mod.rs` are outside the scope list: the perf row is written where the
      class is looked up, and the module doc words the rule.
    - (2) The record is a new `drive` row, written in every perf session that plays a local file (not S16 only): one
      row per playing track, and the lookup does not know the scenario. Both analysis threads can look one track up,
      so a track may have two rows; `drive_tracks` counts tracks.
    - (3) A USB or 1394 device of an odd drive type (neither fixed, removable nor optical) is `Removable`, not an
      external disk, so it is never asked.
    - (4) On Linux a USB disk with no `removable` flag is `ExternalDisk(Unknown)` even when its queue reads `0`: that
      its media is fixed is not known.
  - **Untested.**
    - Real USB hard disks (`Incurs`), bridges that do not answer, FireWire, a USB card reader, Thunderbolt and eSATA
      (still internal), Storage Spaces and VHDs; only the probe's three drives were read.
    - The analysis beside playback from the external SSD in the app (no run), and S16 in any form (the owner's): the
      `drive` row has not been seen in a real run.
    - Linux: type-checked only, `cargo clippy -p oxitide-local --all-targets --target x86_64-unknown-linux-gnu` from
      Windows with a stand-in C compiler and `ar` (they write empty outputs; nothing was linked or run). It found one
      new warning (the property id, dead off Windows; fixed) and T47's three `tag_write` warnings, which `-D warnings`
      still fails on. The app crate was not cross-checked (its Linux code is unchanged). No `queue/rotational` was read
      on real hardware.
- **As landed (T50), 2026-11-27:** guides: `docs/agents/{app-shell,ui}.md` ("The system clock", "Feature-based
  mixes", "Clock times"), `ui/design/DESIGN.md` §2.14 and §2.15.
  - **Files.** `oxitide-app`: new `system_clock.rs`, `commands.rs`, `main.rs`, `remote/rpc.rs`, `Cargo.toml` (the
    `Win32_Globalization` feature of the `windows` dependency; no new crate), `mixes/service.rs` (+ both test files),
    `sources/local.rs` (`LocalMixHost`). `ui/lib/`: new `clock.svelte.ts` and `follow.ts`, `api.ts`,
    `analysisStatus.svelte.ts`, `homeCompose.ts`, `localMixes.ts`, `historyTime.ts`, `historyChart.ts`;
    `components/{HistoryStats,NoticeArea}.svelte`, `settings/{LibraryBackups,LocalSourceBody}.svelte`; `App.svelte`;
    `views/{Home,LocalMix}.svelte`. Locales: one app key (`home.soundUnreachable`) with its note, machine drafts in
    all 23 languages. Tests beside them.
  - **The unreachable row** stands in place of "N of M" when *Analyse library* is on, no sound shelf exists,
    `analysed < needed` and `nothingLeftToAnalyse(status)`: `total > 0`, `analysed + failed >= total`, `away == 0`,
    not `running`, `paused_reason` not `scan`. Wording: "Mixes by sound need at least {needed} analysed tracks. Your
    library has {analysed}." (ICU plural on `needed`).
    - **Basis.** `LocalSoundMixes.analysed` and `AnalysisStatus.analysed` are the same read (`analysis::counts`, the
      current `ANALYSIS_VERSION`, joined with the index's tracks). The row takes its number from the status (the
      newer of the two: Home's sound answer can be cached or 5 s old) and `needed` from the DTO. A status that has
      reached `needed` before the sound answer has keeps "N of M" until the re-read.
    - `total > 0` leaves out the status before its first count read (all zeros) and an empty library.
    - **Not covered:** a track whose file is gone from a connected drive is neither analysed, failed nor away, so a
      library with one keeps "N of M" until *Forget missing*. The status cannot tell it from a track still due.
  - **Play in the chosen order.** `playMix` (the only card Play: Home's rule shelves and the sound carousel) loads
    with `mixOrderFor(id)` for `hasMixOrders` kinds, every page of it; `loadMixRows(id, order)` passes only `"flow"`.
    `similar` and `flow` cards, and the phone, are unchanged.
  - **The empty page's re-read** (`views/LocalMix.svelte`): while a `similar` or `flow` page shows a `reason`, it
    follows `local_analysis_changed` and `local_mixes_changed` through one `createThrottledRead` (5 s, one in flight,
    the last event kept), and reads once more as soon as the listeners are registered. A read swaps in only a complete
    answer; a failed one leaves the empty state; a gone seed shows the gone state. With rows (or on leave) it
    unsubscribes, so a filled page is never reordered.
    - **Backend** (needed for it, see below): `MixService::mix` re-reads the analyses (the T46 pass, waiting up to
      10 s) for an empty similar mix when the current count differs from the pass's and the seed has an analysis now
      (`MixHost::is_analysed`, one row). `seed_not_analysed` / `analysis_off` cost the count and that row per read;
      `too_few` re-reads every stored analysis each time the count has moved, at most every 5 s while its page is open.
  - **The clock command** `system_clock()` → `"h12" | "h24" | null` (async, the read on the blocking pool,
    `NOT_EXPOSED`). Windows: `GetLocaleInfoEx(LOCALE_NAME_USER_DEFAULT, LOCALE_SSHORTTIME)`, the first `H` / `h`
    outside quotes. Linux: `dconf read /org/gnome/desktop/interface/clock-format` (1 s, then killed), else
    `newlocale(LC_TIME_MASK, "")` + `nl_langinfo_l(T_FMT)`, no `setlocale`; null for an unset, `C`, `POSIX` or `C.*`
    locale. Else null. The UI (`systemClock`) asks at boot and on each window `focus` event; the latest read wins; a
    failed call keeps the last answer; no polling.
  - **The helper** (`lib/clock.svelte.ts`): `clockOptions(options)` adds `hourCycle: "h23"` or `hour12: true`;
    `TIME_OF_DAY`; `formatStamp(locale, date)` for medium date + short time. Call sites: History's rows
    (`clockTime`), the stats' peak hour and bar tooltips (`hourLabel`), the hour chart's marks (`hourTicks`), the
    reshuffle hour picker (`LocalSourceBody`), the restored-library notice (`NoticeArea`), the backup list and its
    restore dialog (`LibraryBackups`). No other desktop UI code formats a time of day (searched `Intl`,
    `toLocale*`, `getHours`, `padStart`); relative times, countdowns and durations are not clock times.
  - **Decided against the brief.**
    - (1) A backend change beyond the one command, in `mixes/` and `sources/local.rs`: `local_mix` answered from the
      cached analyses, refreshed only by an index change or by `local_sound_mixes` after 25 more tracks, so a UI
      re-read alone could never fill the page (and not at all for the last tracks of a library).
    - (2) On the empty page both events share the 5 s limit (Home lets `local_mixes_changed` skip it): a `too_few`
      re-read can itself move the shelves, whose event would at once ask for the next.
    - (3) The one extra read after subscribing: an analysis that ends while the page loads sends no further event.
    - (4) "Nothing left" also needs `total > 0`, no file in flight and no scan.
    - (5) Dates with times are not given new options: asked for another clock, `Intl` writes `zh-Hans` / `zh-Hant`
      dates in digits and pads the hour ("04:00 pm"). `formatStamp` leaves the language's own format when the clocks
      agree and otherwise replaces only the time.
    - (6) The stats' hours showed "22:00" without `Intl`; they follow the choice too. While it is unknown they stay
      as before in every language ("22:00", "00 … 24").
    - (7) Linux's C locale is treated as unreadable: its 24-hour format is nobody's choice.
  - **Untested.**
    - The app itself: the new row, a similar page filling during a real analysis, Play from a card, the focus
      re-read in the real webview, times in Rack and at 150 % zoom, the wider 12-hour hour marks in a narrow window.
    - Windows: one uncommitted probe on this machine read a 24-hour short time on an `en-US` profile (16 ms);
      changing the setting while the app runs, and a 12-hour setting, were not tried.
    - Linux: type-checked only (a cross `cargo clippy -p oxitide-app --all-targets --target x86_64-unknown-linux-gnu`
      with T47's stand-in tools rebuilt from their source; nothing linked or run). `newlocale` / `nl_langinfo_l`,
      `dconf` (also from the AppImage's environment) and WebKitGTK's `Intl` with these options are untried. The run
      shows no warning in T50's code; older ones would fail `-D warnings` (`mixes/clock.rs` `civil_from_days`, T46;
      `oxitide-local`'s `tag_write`, T47). The shell-command test ran with PowerShell only.
    - The real `LocalMixHost::is_analysed` (it needs an `AppHandle`; the test hosts read the same way), and the
      cost of the `too_few` re-reads on a large library.
    - Translations are machine drafts.
- **As landed (T51), 2026-11-27:** guides: `docs/agents/app-shell.md` ("The user's mark", "Missing tracks", the job's
  file errors, "The system clock"), `docs/agents/ui.md`, `docs/agents/perf.md` (S16), `ui/design/DESIGN.md` (§2.9's
  drive switch, §2.14's unreachable row, §2.15's progress).
  - **Files.** `oxitide-local`: `analysis.rs` (`missing`, +tests). `oxitide-app`: `analysis/` (`mod.rs`, `rules.rs`,
    `service.rs`, `service/tests.rs`), `system_clock.rs`, `config.rs`, `sources/local.rs` (`LocalRootDto`,
    `root_rows`, the test `FakeLookup`'s classes), `commands.rs`, `main.rs`, `remote/rpc.rs`, `perf.rs`. `scripts/perf/`:
    `check.mjs`, `check.test.mjs`, `s16.mjs`. `ui/`: `lib/api.ts`, `lib/analysisStatus.svelte.ts`,
    `components/LocalFolderList.svelte`, `components/settings/LocalSourceBody.svelte`, their tests and four other
    test files' fixtures; four app keys with notes, machine drafts in all 23 languages. No new dependency or feature.
  - **The missing count.** How a gone file was seen before: the job's `analyze_file` failed, `readable_now` said no,
    and the track was deferred 10 min in memory, then tried again, forever; the index still had the location
    available; a rescan removes a gone file's location (and the track with its last one, `prune_track`); *Forget
    missing* removes unavailable locations. Now a failed file is looked at again (`service::file_now`: the root
    resolved afresh, the same path, then `metadata`): nothing, or a folder, at its path on a connected drive marks
    the location unavailable (`Index::set_location_available`, as playback does, V2-D35), so it is not picked again
    and the library can be done. `oxitide_local::analysis::missing(index, version, away)` counts the tracks neither
    analysed nor failed at this version whose primary location is unavailable on a volume not in `away_volumes`, or
    that have no primary location: one count, read with the other counts whenever they are read (a store, a failure,
    a mark, `note_index`, `drives_changed`). `AnalysisStatus.missing`; disjoint from `away`, `analysed` and `failed`.
    It drops when a rescan lists the folder again (`set_root_available(true)`, then `note_index`) or removes the
    location, or *Forget missing* runs. `nothingLeftToAnalyse` counts analysed + failed + missing. Settings' progress
    line: "N tracks' files are missing, so they can't be analysed. Rescan to find them again, or use “Forget missing”
    to remove them." (ICU plural), after the away line; "Analysed N of M" does not count them as done.
  - **The desktop check.** `in_gnome(XDG_CURRENT_DESKTOP)`: any entry of the colon-separated list equal to `GNOME`,
    case-insensitively (`GNOME`, `ubuntu:GNOME`, `gnome`, `Pop:GNOME` yes; `KDE`, `X-Cinnamon`, a lone
    `GNOME-Flashback`, empty, unset no). Outside it `dconf` is not started and the locale decides.
  - **The mark.**
    - *Storage:* `[local] read_beside_playback`, a sorted list of stored volume ids, one per drive, empty by default
      and for an older `[local]`; kept while the drive is away.
    - *Rule:* `same_drive_yields(class, marked)`: only `ExternalDisk(Incurs | Unknown)` changes (marked → read beside
      playback); every other class answers as T49 landed it, marked or not (`rules::can_be_marked`, tests per class
      with and without the mark). `PlayingDrive.marked` is set from `HostInputs::marked_drives`, cloned under the
      config lock `LocalAnalysisHost::inputs` already takes on each decision; the class is still asked once per
      playing track. A mark counts from the next pick; a cleared mark abandons a file in flight on that drive at the
      helper's next look (≤ 1 s), as a same-drive clash; a set mark affects no file in flight (that drive was skipped).
    - *Command:* `local_read_beside_playback(volume_id, on)`: sync config writer through `write_analysis` (save, then
      wake), in `SYNC_COMMANDS` with its reason, `NOT_EXPOSED`. Setting needs a library folder on the drive (the
      config's roots, memory); clearing always works; the class is not checked (a storage query).
    - *DTO:* `LocalRootDto.volume_id`, `drive_markable` (connected and `can_be_marked`), `drive_marked`.
      `root_rows` (blocking pool, in `local_roots` and `local_add_folder`) asks `drive_class` once per connected
      drive per call, shared by its folders, never for an away drive: on Windows `GetDriveTypeW`, a handle with no
      access rights and one or two property queries; on Linux the mount table and a sysfs walk. Not timed.
    - *UI:* under a markable folder's row, a `Toggle` with "Analyse while music plays from this drive" and "This
      drive doesn't say it's an SSD, so the analysis waits while music plays from it. Turn this on if it is one."; its
      accessible name carries the folder's name. `LocalSourceBody` flips every row with that `volume_id` and the
      config list at once, calls the command, and flips both back on a refusal.
  - **S16's `marked`.** The `drive` row gains `marked` (null with no volume), and its `same_drive_yields` counts the
    mark. `check.mjs` `drive_marked` (`yes`, `no`, `no+yes`; absent for older rows), listed after `drive_class`;
    `perf.md` says to mark an SSD whose bridge does not answer before its `S16-local` / `S16-local-off` pair.
  - **Decided against the brief.**
    - (1) `oxitide-local` gained `analysis::missing`: the count joins `tracks`, `locations`, `analysis` and
      `analysis_failures`, which only that crate reads.
    - (2) The job now writes to the index: a gone file's location is marked unavailable. Without it the index says the
      file is there, the count could come only from the job's in-memory deferrals (lost at restart, refilled one pick
      at a time), and the job retried the file every 10 min. Such a track now shows as unavailable in Local's lists, as
      after a failed play.
    - (3) A gone file that was marked is not also deferred (only when the write fails), so a rescan that finds it
      brings it back at once; the first test caught the 10-minute wait.
    - (4) "Missing" also covers a track whose primary copy is gone while another copy is there (the job reads the
      primary only) until a rescan, and files a scan marked unavailable because their folder on a connected drive
      could not be listed.
    - (5) The command takes the row's new `volume_id`, not the folder id, and refuses to set a mark on a drive no
      library folder is on.
    - (6) Removing a drive's last folder drops its mark (`keep_marks_of_folders`), so adding a folder there later
      starts unmarked.
    - (7) The switch is not in `settingsIndex.ts`: search finds the folders row it sits in.
    - (8) The label says "Analyse" (the app's verb) where the brief says "read".
  - **Untested.**
    - The app itself: the switch in the real Settings (narrow window, Rack, 150 % zoom, forced colours), the missing
      line, Home's unreachable row with deleted files, toggling a real external disk, the real `LocalAnalysisHost`
      marks (it needs an `AppHandle`; the tests set `HostInputs` directly), and `root_rows`' cost on real drives.
    - Playback's own mark of a vanished file does not wake the service: it shows in `missing` at the next count read.
    - At startup with a drive unplugged, before the folders' first presence look, that drive's unavailable files
      count as missing rather than away (one poll; the startup scan holds Home's row meanwhile). Not observed.
    - S16 with `marked` (the owner's).
    - Linux: type-checked only, `cargo clippy -p oxitide-app -p oxitide-local --all-targets --target
      x86_64-unknown-linux-gnu` from Windows with stand-in `pkg-config`, C compiler and `ar` rebuilt for this run
      (they write empty outputs; nothing linked or run). No warning in T51's code; T46's `civil_from_days` and T47's
      three `tag_write` warnings remain, which `-D warnings` would fail on. `in_gnome` under a real session, `dconf`,
      and the class reads behind the switch on real USB disks are untried.
    - Translations are machine drafts.
- **Owner decisions, 2026-11-27** (on the T46 and T47 questions):
  - **Mix tuning (T46 1–3):** the Similar vibe distance cap (1.0), passing over a seed whose mix is empty for the
    next one, and the un-gained flow order stay as landed. They are **provisional defaults**, not settled numbers:
    the cap, the weights, the band cut and the flow costs are to be checked by listening on a real library and
    tuned from it. Keep them as named constants in one place each, so a tuning pass changes numbers, not code.
  - **Read-ahead disk priority (T47 1):** left as is unless the owner's `S16-local` run plays worse than
    `S16-local-off`; then lowering it is weighed again.
  - **Local card tints (T47 2):** yes. Local album and artist cards take their cover's colour on hover, as the
    mix card does (**T48**).
  - **Thunderbolt and eSATA (T47 4):** accepted as internal. The same-drive yield exists for speed (a second
    reader must not starve playback's read-ahead on a slow disk), so the owner asks to look into reading
    **external SSDs** beside playback too (**T49**).
  - **Linux (T47 3, T46 4):** nothing now. Every Linux check waits for the owner's native install after the
    Windows work, together with the KDE/Wayland and GTK/Qt theme integration the owner is unhappy with. The
    btrfs classification is worth fixing and is done then. The list is in
    `notes/2026-11-27-linux-native-v2-checks.md`.
- **Owner decisions, 2026-11-27, later** (on the T48 questions; **T50**):
  - **Unreachable count (T48 1):** when the library cannot reach `needed` (nothing is left to analyse and
    `analysed < needed`), the row says sound mixes need a library of at least that many analysed tracks
    instead of an "N of M" that never moves.
  - **Play on a Home card (T48 2):** follows the order chosen on that mix's page for the session, as the page does.
  - **Similar page (T48 3):** an empty similar page re-reads as analysis progresses (the 5 s limit Home uses),
    so it fills without being opened again.
  - **12/24-hour clock (T48 4):** every clock time in the app follows the operating system's 12/24-hour
    choice, not the app language's default: the reshuffle hour, History's times, notice and backup timestamps.
    Windows: the user's short time format. Linux: the locale's `LC_TIME` time format (KDE's Region settings
    set it), and GNOME's own clock-format when the user has set it. Unreadable: the language's default, as now.
    Dates stay as they are (they spell the month).
  - **T49 starts** beside T50.
- **Owner decisions, 2026-11-27, evening** (on the T49 and T50 questions; **T51**):
  - **Missing files (T50 1):** yes. The backend counts the tracks that cannot be analysed because their file is
    gone, so Home's unreachable row also covers a library with deleted files, without *Forget missing* first.
  - **GNOME's clock setting (T50 2):** it counts only in a GNOME session, so a value left from an old GNOME
    install cannot override KDE's Region settings.
  - **12-hour hour marks (T50 3):** "12 AM … 12 AM" is fine; no change.
  - **Read an external disk beside playback by hand (T49 1):** yes. Not every enclosure passes on the seek
    penalty, so the user can mark an external disk that does not say it is an SSD (or says it seeks) as one to
    read beside playback.
  - **Virtual volumes over several disks (T49 2):** as landed: one slow or unreadable disk under it decides.
- **Owner decisions, 2026-11-28** (on the T51 questions; **T52**, done in the session, no delegate):
  - **Gone files marked unavailable by the job (T51 1):** accepted, as playback does.
  - **"Analysed N of M" (T51 2):** missing tracks count as done, so the line can reach M; they keep their own line.
  - **A drive's mark (T51 3):** dropped with its last folder, as landed.
  - **Settings search (T51 4):** "ssd" (and "external", "analyse", "playing") find the Music folders row, where the
    switch is.
  - **Another copy (T51 5):** not now; a rescan fixes it.
- **As landed (T52), 2026-11-28:** `LocalSourceBody.svelte`'s progress counts `analysed + failed + missing` as done
  (`SourcesPanel.test.ts`: "Analysed 50 of 50" with 3 missing). `settings.keywords.localFolders` gains `ssd external
  disk analyse analyze playing` (its note says why), machine drafts in all 23 languages through
  `apply-draft.mjs` (`ssd` plus each language's words for external, analysis and playback); `settingsIndex.test.ts`
  finds `local-folders` by "ssd". Gates: `npm --prefix ui run check` 0 errors, `npm --prefix ui test` 2285 passed,
  `node scripts/i18n/check.mjs` 0 errors / 219 warnings, `node --test scripts/i18n/i18n.test.mjs` 12 passed. No
  Rust change.
- **As landed (T43), 2026-11-25:** `oxitide-local` (`index/schema.rs` version **4**, `analysis.rs`), `oxitide-app`
  (`analysis/`: `rules.rs`, `watch.rs`, `cache.rs`, `service.rs`, `power.rs`, `e2e.rs`, `testing.rs`; `background.rs`;
  wiring in `sources/local.rs`, `commands.rs` `build_player`), one engine test in `oxitide-audio` (no engine code
  changed), `ui/` (`LocalSourceBody.svelte`, `analysisStatus.svelte.ts`, `api.ts`, `settingsIndex.ts`), `scripts/perf`
  (S16), `scripts/fixtures/make-analysis-fixtures.mjs` and two MP3s; guide: `docs/agents/app-shell.md`, "Local analysis
  and AutoMix's stored measures". For **T46**:
  - **Stored form.** `analysis (track_id, version, features)` holds `TrackAnalysis::to_json` at `ANALYSIS_VERSION` (1);
    `analysis_failures (track_id → tracks ON DELETE CASCADE, version, reason, size, mtime)` holds the tracks that failed
    (`too_short`, `bad_format`, `file`), retried when the primary file's size or mtime changes or the version moves.
    Reads: `oxitide_local::analysis::{candidates(index, &Pick), counts(index, version), stored(index, version, ids),
    primary_volume(index, id)}`, each on its own read-only connection; writes `Index::{store_analysis,
    record_analysis_failure}` (one writer transaction; `false` when the track is gone). T46 reads many tracks'
    features with `stored` (or a bulk read of its own) and `TrackAnalysis::from_json`; `tempo`, `energy_db`,
    `brightness_hz` and `low_end_db` are the similarity inputs (units in "As landed (T42)").
  - **Commands** (all `NOT_EXPOSED`): `local_analysis_status` (async, memory) → `AnalysisStatus { analysed, failed,
    total, running, paused_reason }` (`off`, `perf`, `unavailable`, `scan`, `playback`, `transition`, `battery`,
    `playing`, `drive`, or null); `local_analysis(on)` and `local_analysis_pause_while_playing(on)` (sync config
    writers, in `SYNC_COMMANDS`). Event `local_analysis_changed` (payload: the status), at most once a second, only on a
    change. Config `[local] analysis` (default true, also for a `[local]` written before it) and
    `analysis_pause_while_playing`. `api.ts` mirrors all of it and `TransitionReport.stored_end` / `stored_start`.
  - **Threads.** `oxitide-analysis` (the job, lowest priority via `background::lower_priority`, which the scan thread
    now shares) and `oxitide-analysis-helper` (cache loads, the watchdog over the file in flight, counts, the event).
    The engine's provider is the Local source's `MeasureCache` (made with the source, set in `build_player`); its window
    is the current track and the next 4 local ones (`watch::window`, walking as `Queue::peek_next_index` does).
  - **End to end.** `analysis::e2e`: a scanned temp library, the real job, the real cache, a real engine on the Local
    source with AutoMix on (1 s crossfade, trim silence). All three pairs report `stored_end` **and** `stored_start`:
    44.1 kHz FLAC (`trimmed_out_ms` 10, `trimmed_in_ms` 1), MP3 with LAME-style delay and padding (74 / 10; its
    gapless decode is exactly 5.000 s, checked) and 48 kHz FLAC (10 / 1). The FLACs are written by the test (verbatim
    subframes); only the two MP3s (30 KB each) are committed. ffmpeg 9.1 writes `Lavc` in the Info frame's encoder tag,
    which the generator accepts.
  - **Decided against the brief.**
    - (1) Failures are a table of their own: `features` is `NOT NULL`, and a null-features row would make every reader
      of `analysis` filter it.
    - (2) Only some yields abandon the file in flight: off (and perf-forced off), Local gone, *Pause analysis while
      playing* with playback on, and a local file now playing from the same drive. A scan, a recent start or seek, the
      AutoMix tail and battery wait for the current file to finish (seconds; `analyze_file` cannot pause, and an
      abandoned file is decoded again from its start).
    - (3) The upcoming queue's tracks go first **unless** they are on the playing file's drive: the brief has both
      rules, and the yield wins. With a one-drive library, playing local music analyses nothing until playback stops
      (open question for the owner).
    - (4) A file error is a failure only while the file is still there on a connected drive; otherwise the track is
      deferred for 10 min (gone, or the drive left mid-read). A drive whose root does not resolve is skipped as away
      (10 min), never failed. `Pick` gained `skip_tracks` for that.
    - (5) Seeks are seen as position jumps in the engine's events (over 2.5 s from where playback should be), and a
      resume counts as a start: there is no seek event, and the listener must not touch the commands.
    - (6) S16 forces the job on even with *Analyse library* off and ignores *Pause analysis while playing*, so the
      scenario measures what it is for. Its driver measures from a `measure_start` just before the play.
    - (7) "Analysed N of M" is analysed + failed of this version over all tracks.
    - (8) The "fails mid-track" test is in the engine's tests, because it needs `local::test_hooks` (private to the
      audio crate). It fails with the `failed` guard removed.
    - (9) A finished library stays "done" (null reason) until the index changes, whatever plays: the yields are not
      reported then, so a finished library sends no event per track. Tracks that only wait on a drive that is away stay
      in `total` with no reason shown.
  - **Untested.**
    - The job thread runs at background priority and shares three short locks with the engine's listener
      (`PlaybackWatch`, the cache's window, the service state; each held for a few field writes). All tests ran at
      normal priority, so a preempted holder delaying the listener was not measured.
    - Linux: the gates ran on Windows only, so the `cfg(target_os = "linux")` code (`power.rs` `linux_state`, the
      moved `lower_priority` branch) was not compiled here.
    - The real `LocalAnalysisHost` (it needs an `AppHandle`; the tests use a host over the same source), the event
      reaching a window, and the `build_player` wiring (the e2e test wires an engine the same way by hand).
    - `GetSystemPowerStatus` on a laptop and the Linux sysfs read on real hardware (the parsers are tested).
    - The job's priority in practice, and the read-ahead thread's: on Windows that thread most likely reads at normal
      disk priority (not measured).
    - A library of thousands of tracks (each pick sorts the due tracks; no timing taken), real music, and S16 (the
      owner runs it).
    - The removal path's pause on a real removal (the pause itself is tested).
- **Owner decisions, 2026-11-26** (on the T42–T45 questions; the follow-ups go into the next tasks):
  - **Mix card hover (T45):** the tint is the covers' most common colour. Each of the up-to-four covers goes
    through `coverTint`, similar colours are grouped, and the largest group wins. On a tie, the first cover's
    colour wins. The accent stays the fallback while the tints load or when none can be read.
  - **One-drive libraries (T43):** internal (non-removable) drives are exempt from the same-drive yield. It
    stays for removable and network drives.
  - **Away tracks (T43):** the progress row says how many tracks wait for a drive that is away.
  - **Read-ahead disk priority (T43):** measure the analysis thread's disk priority during S16 first. The
    owner then weighs the pros and cons of lowering it in `oxitide-audio`.
  - **Hidden window (T43):** `local_analysis_changed` is held while the window is hidden to the tray, and the
    latest status is sent when it shows.
  - **S16 (T43):** S16 uses longer pinned tracks, so the job gets more than ~10 s per track.
  - **Stored size (T42):** under 8 KB per analysed track is accepted.
  - **Stored-length tolerance (T42):** 0.5 s is kept for now. The transition report gains the measured
    length difference, so the value can be tuned from real plays.
  - **Daily reshuffle (T44):** at a time the user picks, in local time (a setting), not 00:00 UTC.
  - **Mix thresholds (T44):** kept as landed (shelf minimums 10 and 25, 100 tracks, ≤ 12 genres, On repeat ≥ 2
    full plays in 30 days, Rediscover ≥ 3 plays with the last over 60 days ago). To be tuned later, on a real
    library.
  - **Sign in from Home (T45):** done on the integration branch. The invitation asks `settingsJump` for
    `TIDAL_SIGN_IN_ROW` (`tidal-sign-in`, the TIDAL card's sign-in row). Settings then scrolls to that row, rings
    it and focuses the form's first control. The row is a *jump-only* row (`JUMP_ROWS` in
    `lib/settingsJump.svelte.ts`), not a search entry: it shows only while TIDAL is on and signed out, and a
    search result must never land on a missing row. Last.fm and ListenBrainz stay on *Connections*: the owner
    chose the link fix over regrouping.
  - **T45 1, answered (owner, 2026-12-05):** a signed-out TIDAL-only Home does **not** show the full sign-in page
    again; it stays Home with a Sign in button. Since the invitation is then Home's only block, it is drawn as a
    centred panel (heading, the invitation sentence, the primary Sign in button) instead of the compact row, so the
    page does not read as one that failed to load. Beside Local's shelves it stays the compact row. Landed on
    `fix/v2-home-signin-panel` (`Home.svelte`, `HomeSources.test.ts`, `DESIGN.md` §2.14); no new strings.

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
| T46 | app | Feature-based mixes (backend): "similar vibe" from a seed, flow mixes and flow order; the reshuffle time | T43, T45 |
| T47 | app + audio + ui | The owner's follow-ups on T42–T45 (2026-11-26): drives, away count, hidden window, S16, length difference, mix card tint | T43, T45 |
| T48 | ui | Feature-based mixes (UI): the seed's menu entry, Home's sound shelves and the analysing row, flow order, the reshuffle setting; local card tints | T46, T47 |
| T49 | local + app | External SSDs beside playback: the seek penalty in the strict drive class (owner, 2026-11-27) | T47 |
| T50 | ui + app | The owner's follow-ups on T48 (2026-11-27): the unreachable count, Play in the chosen order, the similar page's re-read, the system's 12/24-hour clock | T48 |
| T51 | app + ui | The owner's follow-ups on T49 and T50 (2026-11-27, evening): missing files in the count, GNOME's clock in GNOME only, an external disk read beside playback by hand | T49, T50 |
| T52 | ui | The owner's answers on T51 (2026-11-28): missing files count as done in "Analysed N of M", "ssd" finds the folders row (in the session, no delegate) | T51 |

Waves: **1** T42 + T44 (disjoint: `oxitide-audio` vs `oxitide-local` index + `oxitide-app` mixes).
**2** T43 + T45. **3** T46 + T47 (`mixes/` vs `analysis/`; both touch `api.ts`, `commands.rs` and the
locales, merged by hand). **4** T48. **5** T49 + T50 (`oxitide-local` `volume/` and `analysis/` vs `ui/` and
one app command; both may touch `docs/agents/app-shell.md` and this plan, merged by hand). **6** T51 alone. T46 was one app + ui
task in the first outline; it is split as T44/T45 were, because the backend alone is T44's size.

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

## T43 — the analysis job, stored analyses, the engine using them (local + app + ui)

**Scope:** `crates/oxitide-local/` (the `analysis` table's reads and writes, "what needs analysing"),
`crates/oxitide-app/` (an `analysis/` module: the job thread, its scheduling and yields, the
engine's `MeasureSource`, the config fields and commands, `remote/rpc.rs` classification),
`crates/oxitide-audio/` **only** if the engine must expose a small read the job needs (say what and
why; no planner change), `ui/` (Settings → Sources → Local: the two toggles and the progress line;
`api.ts` mirrors), `scripts/perf/` (scenario S16), `docs/agents/app-shell.md`, `docs/agents/perf.md`.
Spec: V2-D14, V2-D28, V2-D42.

**Read first:** this plan's "As landed (T42)" (the API, the JSON, the provider's rules: **it runs on
the playback worker and must answer from memory**); "As landed (T44)" (`added_at`, its reads);
`docs/agents/audio.md` "AutoMix measures and the track analysis"; `oxitide-local`'s index
(`schema.rs` `analysis`, `write.rs` — the delete on a track's removal, `index/mod.rs` the writer,
`read.rs` the counts); `sources/scan_host.rs` (`lower_priority`, how a scan runs and announces,
its control and stop); `sources/local.rs` (how a local `TrackRef` maps to a `tracks.id` and a
path); M5's "As landed (T39)" (a read-only pass on its own connection, the debounced recompute);
`perf.rs` and `docs/agents/perf.md` (scenarios, `OXITIDE_PERF_SCENARIO`, budgets).

### What to build

- **The job.** One background thread (`std::thread`, never a tokio worker), started when Local is
  enabled and set up, at the lowest OS priority (reuse `scan_host.rs` `lower_priority`; move it to
  a shared place if both need it). One track at a time: pick the next track, decode and analyse it
  with **`oxitide_audio::analysis::analyze_file(path, cancel)`** (not your own decode or downmix:
  stored positions are anchored to exactly the frames playback decodes), store the JSON, repeat.
  Memory stays at one track's analyser state. It stops within ~1 s at exit or when Local is turned
  off (`cancel` is checked before every decoded buffer), and never holds the index writer while
  decoding.
- **What needs analysing.** A track with no `analysis` row, or one whose `version` is not
  `ANALYSIS_VERSION` (a version bump re-analyses everything; oldest version first is fine). A
  tag-only edit keeps the audio key and so the row; a changed audio key is a new track row (V2-D32),
  so it is picked up as new. A track whose analysis fails (`TooShort`, `BadFormat`, a file error) is
  recorded so it is not retried on every pass: store a failure marker you define (read `schema.rs`
  first: whether `features` may be null decides between a null row with a reason and a new column;
  any schema change goes through `local.db`'s migration path, **numbered after T44's `added_at`
  migration**, which is on your base) and retry it only when its location's file changes
  (size/mtime) or on a version bump. Offline volumes are skipped, not failed.
- **Order:** the upcoming queue's local tracks first (the next few items after the current one;
  re-read when the queue changes), then recently added (T44's `added_at`, newest first), then the
  rest (any stable order).
- **Yields** (the job waits, then continues where it was; a yield never discards a complete
  result):
  - while a scan runs (the scan host says so) and for a few seconds after;
  - for ~10 s after a track starts or a seek;
  - while the engine plans an AutoMix transition (the last part of a track with AutoMix on; pick a
    rule you can observe without changing the planner, e.g. the job sleeps while the playing
    track's remaining time is under 30 s with AutoMix on);
  - while playing, it skips files on the **same volume** as the playing local file (spinning-disk
    contention), and comes back to them later;
  - **on battery** (Windows `GetSystemPowerStatus`; Linux `/sys/class/power_supply/*/online` for
    the mains supply; unknown → treat as mains), it pauses and resumes on mains;
  - *Pause analysis while playing* (below) on: no analysis while playback is playing;
  - forced off under `OXITIDE_PERF_SCENARIO` **except** in S16 (below), which turns it on.
- **Storing.** Through `oxitide-local`'s writer (add the write functions there: upsert one track's
  analysis, record a failure), short transactions, never during a scan's write. Reads (the next
  batch to analyse, counts, one track's measures) on a read connection of their own, as T39's pass.
- **The engine's provider.** Implement T42's `MeasureSource` in the app and set it with
  `Engine::set_measure_source` at startup (it lives as long as the engine; nothing drops under
  `AppState`'s lock). It answers **only from an in-memory cache**: when a track starts and when the
  queue changes, a helper thread (not the playback worker, not the main thread) loads the stored
  measures (`TrackAnalysis::from_json(..).measures()`) of the current track and the next few local
  ones into the cache, **only rows whose `version` is `ANALYSIS_VERSION`** and that pass
  `from_json`; a miss answers `None` (live). TIDAL refs answer `None` always. When the job
  stores a track that is in the upcoming window, it refreshes the cache. With AutoMix off the
  engine never asks, so nothing else changes.
- **Settings → Sources → Local** (config in `LocalConfig`, written by the existing sync config
  writers): *Analyse library* (on by default) and *Pause analysis while playing* (off by default),
  each with help text that states the costs (CPU while it runs, on the order of 10 MB of memory
  per track at a time, a few KB per track in the local library database, laptops pause on
  battery); a progress line "Analysed N of M" (failed tracks counted as done, and said: "N
  couldn't be analysed"), live while it runs. Turning *Analyse library* off stops the job; stored
  analyses stay and keep being used.
- **Commands:** a status read (`analysed`, `failed`, `total`, `running`, `paused_reason` as data:
  `battery`, `playing`, `scan`, `off`…) and its change event (throttled, at most ~1/s), the config
  writers. Classify each in `remote/rpc.rs` (all `NOT_EXPOSED` unless you argue otherwise).
- **`api.ts`:** mirror the status DTO and event; add `stored_end` / `stored_start` to the
  `TransitionReport` mirror (T42 left them out).
- **S16 perf scenario** (V2-D42, `docs/agents/perf.md`'s pattern): playback while the job analyses
  a fixture library; budgets: no underruns, S4's advance gaps unchanged, `long_task_max_ms` ≤ 100.
  Add it to `scripts/perf` with its corpus/fixture instructions; **running it is the owner's**.
- **i18n:** every new string through `t()` with a translator note; add the keys to every locale as
  M5 did (machine drafts, marked the way M5 marked them); `check.mjs` stays at 0 errors and the
  warning count does not rise above 219.

### Tests

**End to end (the one that matters most):** write a fixture file, analyse it with `analyze_file`,
store it, play it and a second analysed file through a real engine (the audio crate's test fake
outputs, or the app's existing engine test harness) with the app's provider set and AutoMix on, and
assert the `TransitionReport` says `stored_end` **and** `stored_start`. Do it for a FLAC, a lossy
file with encoder delay (MP3 or AAC/M4A, whichever the decoder handles gaplessly) and a 48 kHz file.
T42 only tested `analyze_file` on a synthesized 8 kHz WAV: if playback's decoded length and the
analysis's `duration_s` disagree by more than 0.5 s, every stored end silently falls back to live
and nothing else fails, so this test is the guard. Also from T42's untested list: a local file that
fails mid-track falls back to live for its end (the engine's `failed` guard), and the provider
answers within a stated bound (e.g. under 1 ms from the cache, measured in a test with a loaded
cache).

The picker (unanalysed and old-version first by the order above; failures not retried until the
file changes or the version bumps; offline volumes skipped); each yield rule as a pure decision
function over plain inputs (scan, recent start/seek, AutoMix tail window, same volume, battery,
pause-while-playing, perf env) plus one threaded test that the job actually waits and resumes;
cancellation and stop within the bound; store and read back through `local.db` (temp dirs,
synthesized files, never the real app data folders); a track removed from the index drops its
analysis (the existing cascade); the provider (a hit after the cache is loaded, a miss → `None`,
TIDAL → `None`, an invalid or old-version stored row → `None`, never blocking: it takes no lock the
job or a loader can hold for long); the commands and the event throttle; the Settings section
(component tests: toggles write the config, the progress line words N of M and the failure count);
the remote classification test.

### Gates

`cargo metadata --locked`, `cargo fmt --all -- --check`, `cargo test --workspace --no-fail-fast`,
`cargo clippy --workspace --all-targets -- -D warnings` (and the app crate's with
`--features release-identity`), `npm --prefix ui run check`, `npm --prefix ui test`,
`npm --prefix ui run build`, `node scripts/i18n/check.mjs`, `node --test scripts/i18n/i18n.test.mjs`.

---

## T45 — the combined Home and the mix page (ui)

**Scope:** `ui/` only: `views/Home.svelte` (and new components under `lib/components/`), a new
`views/LocalMix.svelte`, `lib/nav.svelte.ts` (the `local-mix` route and its restore),
`lib/sourceGate.ts` (`home` leaves `TIDAL_ROUTES`; `startRouteFor("local")` becomes Home),
`lib/titles.ts`, `views/LocalArtist.svelte` (*More from this artist*), the phone remote's pages
(`ui/src/remote/`), locales and notes, `ui/design/DESIGN.md` (and per-mode files if a mode needs
its own look), `docs/agents/ui.md`. **No Rust**: T44 left no backend to do; if something is
missing, stop and say so in the report instead of adding it. Spec: V2-D11, V2-D15.

**Read first:** this plan's "As landed (T44)" (commands, DTOs, ids, kinds, title parts,
thresholds, the event); `docs/agents/ui.md` (Home/Explore/search, page data cache, name links,
drag and drop); `views/Home.svelte` as it is (how TIDAL's home loads through `viewCache`, its
rows and hero); `lib/sourceGate.ts` and its tests; `views/LocalTracks.svelte` and
`views/LocalArtist.svelte` (how Local rows render, play, show availability and apply content
filters; the `TrackSummary → QueueItem` helper); `api.oxitidePlaylistCreate` (T34: an OxiTide
playlist from `QueueItem` snapshots); the remote's Local pages.

### What to build

- **Home is every source's.** `home` leaves `TIDAL_ROUTES`, so Home never turns into TIDAL's
  sign-in. Order: **personal shelves first, TIDAL editorial last and labelled** (V2-D11):
  1. Local's *Recently added* and *On repeat*;
  2. TIDAL's personal rows (the user's own mixes, recently played, their history-driven rows)
     when TIDAL is enabled and signed in;
  3. Local's *Rediscover*, *Never played*, decade and genre shelves;
  4. TIDAL's editorial rows under a "From TIDAL" heading.

  Classifying TIDAL's rows as personal or editorial needs a signal in the home DTOs that is not a
  row's English title: find one (module type, the row's link target, a "for you" flag…), state it
  in the report, and put anything you cannot classify with editorial. TIDAL signed out but
  enabled: Local's shelves, then one compact row inviting sign-in (not the full sign-in page).
  TIDAL disabled: Local's shelves only. Local off or not set up: today's TIDAL Home, unchanged.
  Local on with no shelf yet (a small or new library): a short empty state saying mixes appear as
  the library grows and gets played, with a link to the Local albums.
- **A mix shelf** is a card per mix (`LocalMixShelf`): a cover mosaic of up to four `covers` (one
  cover fills the card; none uses the existing placeholder), its title worded from `kind` and
  `parts` through `t()` (seven kinds: whole sentences with placeholders, e.g. "{genre} mix",
  "The {decade}s"), the track count, and a play button on hover/focus like other Home cards. It
  opens the mix page. Shelves reload on `local_mixes_changed` (invalidate the cache entry; no
  polling).
- **The mix page** (`local-mix` route `{ name: "local-mix", id }`, restored by nav like the other
  Local routes, its title in `titles.ts`): header (mosaic, title, count), *Play*, *Shuffle*, the
  rows as the Local track lists render them (availability, explicit/content filters, row menus,
  drag through `lib/dragDrop.svelte.ts`), all pages loaded (a mix is ≤ 100 tracks; page 200), and
  *Save as playlist*, which creates an OxiTide playlist named from the mix title (editable in the
  existing create dialog if one exists) with the rows' `QueueItem` snapshots. An id that is no
  longer a mix (T44's error `that mix is not in the library any more`) shows a short "this mix is
  gone" state with a way back to Home, not an error toast loop.
- **More from this artist** on a local artist page: when `localArtistMix(artistRef)` has
  `track_count > 0`, a button (or a small shelf) that opens `local-mix` with `artist:<id>`.
- **Start route:** `startRouteFor("local")` returns Home; update its tests.
- **Phone remote:** a *Mixes* entry under Library listing the shelves and a mix page that plays
  it (the reads are allowlisted), following the remote's Local pages.
- **Rules:** semantic tokens only, no mode branching; width-driven layout in CSS; `viewCache` loads
  inside `untrack`; every string through `t()` with notes, added to every locale as M5 did
  (machine drafts), `check.mjs` at 0 errors and no more than 219 warnings; `DESIGN.md` updated.

### Tests

`sourceGate` (Home not TIDAL's, the start route); Home's composition as a pure function (source
states × which shelves exist → the ordered sections, including the classification of TIDAL rows
on fixture DTOs and the unclassifiable → editorial rule); the shelf card (title per kind and part,
mosaic of 0/1/4 covers, count); the mix page (loads every page, Play/Shuffle build the queue from
the rows, unavailable rows behave as in Local lists, *Save as playlist* calls
`oxitidePlaylistCreate` with the snapshots, the gone-mix state); the artist page entry (shown at
`track_count > 0`, hidden at 0); the reload on `local_mixes_changed`; nav restore of `local-mix`;
the remote pages.

### Gates

`npm --prefix ui run check`, `npm --prefix ui test`, `npm --prefix ui run build`,
`node scripts/i18n/check.mjs`, `node --test scripts/i18n/i18n.test.mjs`. (No Rust changes; if any
slipped in, run the Rust gates too.)

---

## T46 — feature-based mixes, backend (app)

**Scope:** `crates/oxitide-app/src/mixes/` (new rules over stored analyses, the flow ordering, the commands, the day
boundary), `crates/oxitide-app/src/config.rs` (one `[local]` field), `commands.rs` / `main.rs` (new commands),
`remote/rpc.rs` (classification), `crates/oxitide-local/` **only** for a bulk read of stored analyses if
`analysis::stored` does not fit (say why), `ui/src/lib/api.ts` (DTO mirrors and `api.*` only; **no UI**: T48 builds
it), `docs/agents/app-shell.md` ("Local mixes"). **Not** `analysis/`, `engine.rs` or `LocalSourceBody.svelte`
(T47 runs in parallel and owns them). Spec: V2-D15 (feature-based mixes), V2-D14/D28 (analysis), V2-D11 (Home).

**Read first:** this plan's "As landed (T42)" (the JSON: `tempo`, `energy_db`, `brightness_hz`, `low_end_db`,
`end.summary.ending`, `start.summary`), "(T43)" (`analysis::stored`, `ANALYSIS_VERSION`, `AnalysisStatus`, the
`local_analysis_changed` event), "(T44)" (`mixes/rules.rs`: kinds, ids, parts, thresholds, `day_of` / `seed`,
`mixes/service.rs`: the cache, the debounce, `local_mixes_changed`), "(T45)" (how the UI reads shelves: a new kind
needs a `mixTitle` case, which T48 adds), and the owner's decisions of 2026-11-26 above. Code: `mixes/`,
`oxitide-local/src/analysis.rs`, `oxitide-audio`'s `analysis` (`TrackAnalysis::from_json`; do not change it).

### What to build

- **Features for mixes.** Read every current-version stored analysis once per recompute (a bulk read on the
  mixes' own read-only connection; ~5–8 KB a row, so 10,000 tracks is tens of MB of JSON: parse each row into a
  small `MixFeatures` struct and drop the JSON). `MixFeatures`: tempo (bpm and confidence; a confidence under
  T42's 0.35 counts as no tempo), level (mean of `energy_db`), the energy curve's **shape** (resampled to a fixed
  number of points, mean removed), brightness (log of `brightness_hz`), `low_end_db`, the `ending` kind and the
  start's `cold_open` / `intro_s` / `lead_silence_s`. Pure functions, tested on hand-built inputs.
- **Similarity.** A distance between two tracks over those features, each term standardised over the library's
  analysed tracks (z-scores, so no feature dominates by its units). Tempo compares octave-folded (a half or
  double tempo is close: the log₂ ratio's distance to the nearest integer) and drops out when either side has
  none. Weights are named constants, stated in the report and in `app-shell.md`. Never a network call, never a
  track id sent anywhere.
- **"Similar vibe" mix** (`similar:<local track id>`, kind `similar`, parts `{ track: {ref, title, artist} }`):
  the seed first, then its nearest analysed tracks, at most 50, with at most 2 per album and 4 per artist
  (constants), ordered by the flow order below starting from the seed. Asked by
  `local_similar_mix(track_ref, page)` and by `local_mix("similar:<id>", page)`. A seed that is not analysed
  yet, or has fewer than 10 neighbours within a distance cap, answers an empty page with a **reason** (below),
  not an error. A seed no longer in the library is T44's "not in the library any more" error.
- **Home's sound shelves**, listed by a read of their own, `local_sound_mixes() -> LocalSoundMixes { shelves,
  analysed, needed }`. `analysed` is the number of current-version analyses; `needed` is the threshold below,
  so T48's row can say "N of M" without a constant of its own. `local_mixes` does not change, so T45's Home and
  the phone are untouched until T48. The shelves:
  - **Similar vibe** shelves seeded from the user's own listening: up to 2, from the most played analysed local
    tracks of the last 14 days (completed plays; one seed per artist; the day's seed breaks ties), each shown
    only when its mix reaches 10 tracks.
  - **Flow** mixes (kind `flow`, parts `{ band }`): the analysed library split into up to three bands of
    level and tempo (`calm`, `steady`, `lively`; state how the cut points are chosen: library quantiles, so a
    quiet library still gets three bands), each a mix of up to 50 tracks from its band, picked with T44's
    daily seed, then flow-ordered. A band under 25 analysed tracks is left out.
  - None of them shows until at least 100 tracks are analysed (constant).
- **Flow order.** A transition cost between a track's end and the next one's start: tempo distance (octave
  folded, skipped without tempo), level step (end body vs start body; say whether you add ReplayGain from the
  index or use the un-gained levels, and why), and a small table of ending × opening kinds (for example a
  `hard_stop` into a `cold_open` is fine, a long `fade_out` into a long quiet intro is not; constants, stated).
  Order: greedy nearest neighbour from the given start, then 2-opt passes until no gain or a bound; at most 100
  tracks, so it runs in milliseconds; deterministic for the same input. Tracks without an analysis keep their
  place relative to each other and go after the analysed ones.
  - `local_mix(id, page, order)`: `order` is `"mix"` (today's order, the default, so T45's calls are unchanged)
    or `"flow"` (the whole mix flow-ordered, then paged). A flow-ordered page of the same mix on the same day
    is stable across pages.
- **Why a mix is empty, as data.** `LocalMixPage` gains `reason`: null, `"seed_not_analysed"`, `"too_few"` or
  `"analysis_off"`, so the UI can say why instead of "this mix is gone". T45's rule for the gone state
  (`track_count == 0`) keeps working for a null reason.
- **The reshuffle time** (owner, 2026-11-26): the mixes' day starts at a time the user picks, in **local
  time**, instead of 00:00 UTC. Config `[local] mixes_day_start_hour` (0–23, default 4, also for a `[local]`
  written before it) and a sync config writer `local_mixes_day_start(hour)` (`SYNC_COMMANDS`, `NOT_EXPOSED`)
  that recomputes and sends `local_mixes_changed`. `day_of` takes the local UTC offset at that instant (from
  the OS; a dependency only if the existing ones cannot give it, said in the report) and the hour, as plain
  inputs, so tests pin both. DST: the day is the local calendar date of `now − hour`; test a DST change.
- **Recompute.** The sound shelves recompute with the rule shelves (T44's debounce: scans, finished plays,
  the day), and also as the library is analysed: `local_sound_mixes` reads the current-version count
  (`analysis::counts`, one cheap query) and recomputes when it has grown by a stated step since the last
  compute (for example 25 tracks, or crossing `needed`), else answers from the cache. **No hook into
  `analysis/`** (T47 owns it) and no backend listener on `local_analysis_changed` (T47 holds that event while
  the window is hidden). T48's Home re-reads on that event, so shelves appear as the analysis runs.
- **Commands:** `local_similar_mix(track_ref, page)` and `local_sound_mixes()` (async, reads off tokio
  workers, `ALLOWLIST` like the other mix reads), `local_mix` gains `order` (the remote's `local_mix` mapping takes it too, optional),
  `local_mixes_day_start` (above). Every new command in `generate_handler!` and classified.
- **`api.ts`:** mirror `reason`, `order`, `LocalSoundMixes`, `api.localSimilarMix`, `api.localSoundMixes`,
  `api.localMixesDayStart` and `Config.local.mixes_day_start_hour`, so T48 only builds UI. Keep the new kinds
  (`similar`, `flow`) and their parts **out of** `LocalMixKind`: mirror them as `LocalSoundMixKind` (and the
  shelf type that carries it). Adding them to `LocalMixKind` would leave `mixTitle`'s literal-key switch
  without cases and fail `npm --prefix ui run check`. T48 merges the two and words the titles.

### Tests

The features from hand-built `TrackAnalysis` JSON (no tempo under the confidence floor, the shape's mean removed,
brightness on a log scale); the distance (octave folding: 60 vs 120 BPM close, 90 vs 120 not; a missing tempo
drops its term; standardisation over a fixture library; symmetric, zero for a track and itself); the similar mix
(seed first, album and artist caps, the 10-neighbour floor and the distance cap, each `reason`); the flow bands
(quantile cuts, a band under 25 left out, nothing under 100 analysed); the flow order (a hand-built set whose best
chain is known; deterministic; unanalysed tracks after the analysed in their own order; 100 tracks under a stated
time); `local_mix` with `order: "flow"` paged across two pages; the day boundary (hour and offset as inputs, the
default 4, a DST change, the next day differs); the recompute on read (a cache hit below the step, a recompute
past it or across `needed`); the remote
classification test and the `SYNC_COMMANDS` test.

### Gates

`cargo metadata --locked`, `cargo fmt --all -- --check`, `cargo test --workspace --no-fail-fast`,
`cargo clippy --workspace --all-targets -- -D warnings` (and the app crate's with
`--features release-identity`), `npm --prefix ui run check`, `npm --prefix ui test`.

---

## T47 — the owner's follow-ups on T42–T45 (app + audio + ui)

**Scope:** `crates/oxitide-app/src/analysis/` (the drive rule, the away count, holding the event while hidden),
`crates/oxitide-app/src/` where the window's visibility is known (`window.rs`, `tray.rs`, `main.rs`'s window
events), `crates/oxitide-audio/src/engine.rs` (one `TransitionReport` field) and the analysis read-ahead **only
to measure it** (below), `scripts/perf/` (S16), `ui/src/lib/components/settings/LocalSourceBody.svelte` and
`analysisStatus.svelte.ts` (the away line), `ui/src/lib/components/{LocalMixShelf,MixMosaic}.svelte` and
`ui/src/lib/coverTint.ts` (the tint), `api.ts` mirrors, locales and notes, `ui/design/DESIGN.md`,
`docs/agents/{app-shell,audio,perf}.md`. **Not** `mixes/` or `config.rs`'s mix fields (T46 runs in parallel).
Spec: V2-D28, V2-D42; the owner's decisions of 2026-11-26 above.

**Read first:** this plan's "As landed (T43)" (the yields, `paused_reason`, the helper thread, the event
throttle, S16, "Untested") and "(T45)" (the mix card, the mosaic); the owner's decisions above;
`background.rs` (`lower_priority`: `THREAD_MODE_BACKGROUND_BEGIN` on Windows, which lowers that thread's CPU
**and I/O** priority; nice 19 and idle ioprio on Linux); `oxitide-audio`'s local decoder (`local::open`, the
reader thread it starts: it is that thread, not the job's own, that reads the file); `MediaCard.svelte` and
`coverTint.ts` (how a card's tint is read, cached and queued).

### What to build

- **Internal drives skip the same-drive yield.** Classify the playing file's volume: internal (keeps
  analysing while it plays), or removable / external / network (keeps T43's yield). On Windows, a USB or
  FireWire hard disk often reports `DRIVE_FIXED`, so `GetDriveTypeW` alone is not enough: use the storage
  bus type (`IOCTL_STORAGE_QUERY_PROPERTY` → `BusType`: USB, 1394, SD, MMC = external; `DRIVE_REMOTE` =
  network) or say what you used instead and why. On Linux, `/sys/block/<dev>/removable` and whether the
  device sits under a USB path; network filesystems are external. Unknown → external (the safe side). A pure
  decision function over the classification, plus the platform reads behind a small trait so tests do not
  touch real disks. Linux code must compile: say whether you could build it (WSL, `docs/linux-build.md`).
- **The away count.** `AnalysisStatus` gains `away` (tracks waiting only on a drive that is away). The
  progress row adds one line, "N tracks wait for a drive that's away", only when N > 0 (ICU plural).
- **Hold the event while hidden.** While the main window is hidden to the tray, `local_analysis_changed` is
  not sent; the latest status is sent once when the window shows (any path that shows it: tray click, the
  single-instance relaunch, a hotkey). Find where visibility changes today and add one hook; do not poll.
  Minimised (taskbar) is not hidden: keep sending.
- **S16 on longer tracks.** Pin longer tracks in S16 (at least 4 minutes, so the job gets real time between
  AutoMix tails); state the corpus change in `perf.md`. Keep S16's budgets.
- **Measure the read-ahead's disk priority.** In S16, record whether the analysis's file reads compete with
  playback's: the decoder's reader thread priority as the OS reports it, and playback's read-ahead health with
  the job on vs off (whatever the engine already counts: buffer level, late reads, underruns). Report the
  numbers' meaning and a short pros and cons of lowering that thread's I/O priority (it is in `oxitide-audio`,
  shared with playback's reader). **Do not change the priority**: the owner decides after S16.
- **The length difference in the transition report** (owner, on T42's 0.5 s tolerance): `TransitionReport`
  gains `stored_length_diff_ms` (null when no stored end was looked at; else the difference between the
  stored `duration_s` and where the tail ends, signed, whether or not it was within the tolerance). Mirror it
  in `api.ts`. The tolerance itself does not change.
- **The mix card's tint** (owner): the hover tint is the covers' most common colour. Each of the up-to-four
  covers goes through `coverTint` (its cache and queue, as `MediaCard`), similar colours are grouped (a pure
  function: say the colour space and the threshold, e.g. ΔE in OKLab), the largest group wins, a tie goes to
  the first cover in order, and the accent stays while the tints load or when none can be read. Card only; the
  mix page header does not change. Forced colours drop it, as `MediaCard`'s does.
- **i18n / design:** the new line through `t()` with a note, added to every locale (machine drafts, as M5);
  `check.mjs` at 0 errors and at most 219 warnings. `DESIGN.md` §2.14 (the tint) and §2.15 (the away line).

### Tests

The drive decision (internal while playing → analyse; removable, external bus, network and unknown → yield) and
the classification's parsing from recorded inputs (Windows bus types; Linux sysfs fixtures); the away count
(counts only tracks that wait on an away drive; the line's wording and plural); the hold (hidden → no event; shown
→ one event with the latest status; minimised → events as before); `stored_length_diff_ms` (null without a stored
end, signed, set outside the tolerance too) through the engine's existing transition tests; the tint grouping
(four similar → that colour; two pairs → the pair with the first cover; all different → the first; none → accent)
and the card (a component test with mocked tints); `node --test scripts/perf/check.test.mjs` for S16's changes.

### Gates

`cargo metadata --locked`, `cargo fmt --all -- --check`, `cargo test --workspace --no-fail-fast`,
`cargo clippy --workspace --all-targets -- -D warnings` (and the app crate's with
`--features release-identity`), `npm --prefix ui run check`, `npm --prefix ui test`,
`npm --prefix ui run build`, `node scripts/i18n/check.mjs`, `node --test scripts/i18n/i18n.test.mjs`,
`node --test scripts/perf/check.test.mjs`.

---

## T48 — feature-based mixes, UI (ui)

**Scope:** `ui/` only: `lib/api.ts` (merging the kinds), `lib/mixTitle.ts`, `lib/localMixes.ts`, `lib/menus.ts` /
`lib/rowActions.ts` (the row menu entry), `lib/components/PlayerBar.svelte` (the now-playing menu),
`views/Home.svelte` (and components under `lib/components/`), `views/LocalMix.svelte`,
`lib/components/settings/LocalSourceBody.svelte` and `lib/settingsIndex.ts` (the reshuffle hour),
`lib/components/MediaCard.svelte` and the local views that use it (the local card tints), the phone remote
(`ui/src/remote/`: `mixTitle.ts`, `convert.ts`, its Local mix pages), locales and notes, `ui/design/DESIGN.md`,
`docs/agents/ui.md`. **No Rust**: T46 and T47 left no backend to do; if something is missing, stop and say so in
the report instead of adding it. Spec: V2-D15, V2-D11.

**Read first:** this plan's "As landed (T46)" (commands, DTOs, kinds, ids, parts, `reason`, `order`, the
thresholds, the day start), "(T45)" (Home's composition, `LocalMixShelf`, the mix page, the gone state, the phone's
Mixes pages), "(T47)" (the mix card's tint, `commonTint`, `coverTint`'s `local` option, the `away` line), the owner's
decisions of 2026-11-26 and 2026-11-27 above; `docs/agents/ui.md` (Home, page data cache, name links, drag and
drop); `docs/agents/app-shell.md` "Feature-based mixes". Code: `views/Home.svelte`, `lib/localMixes.ts`,
`views/LocalMix.svelte`, `lib/mixTitle.ts` and `remote/mixTitle.ts`, `lib/menus.ts`, `lib/settingsJump.svelte.ts`,
`lib/settingsIndex.ts`, `lib/components/MediaCard.svelte`.

### What to build

- **One kind type.** Merge `LocalSoundMixKind` into `LocalMixKind` (and the sound shelf type into
  `LocalMixShelf`), so every mix goes through the same card, page and title code. Make `LocalMixPage.reason`
  required (the backend always sends it; update T45's fixtures).
- **Titles** (`mixTitle`, both the desktop's and the remote's), through `t()` as whole sentences:
  - `similar`: "Similar to {title}" from `parts.track.title`; when the title is empty (the row could not be read),
    a title that does not need it ("Similar vibe").
  - `flow`: one title per band ("Calm flow", "Steady flow", "Lively flow" or better wording, with translator notes
    saying these are moods of a mix, not tempo terms).
- **The seed's entry.** *Similar vibe* in the row menu of every **local** track (Local lists, the mix page, local
  rows in search and in playlists, wherever `menus.ts` builds a local track's menu) and in the now-playing menu
  when a local track plays. It opens `local-mix` with `similar:<id>` (`api.localSimilarMix` is the same read). Not
  shown for TIDAL tracks. No disabled state: the page explains an empty mix (below).
- **Home's sound shelves.** `api.localSoundMixes()` loaded like Local's other shelves (through `viewCache`, inside
  `untrack`), shown as their own carousel after Local's other shelves and before TIDAL's editorial rows, with a
  heading ("Mixes by sound" or better). The similar shelves come first, then the flow ones, in the order sent.
  Re-read on `local_analysis_changed` (throttled: at most one read in flight, and not more often than every 5 s)
  and on `local_mixes_changed`; invalidate the cache entry, no polling.
- **The analysing row.** With Local on, while `shelves` is empty:
  - *Analyse library* on and `analysed < needed`: a compact row that explains itself, "More mixes appear as your
    library is analysed: {analysed} of {needed}" (ICU plural where needed). It updates with the re-reads above.
  - *Analyse library* off: a compact row saying the sound mixes need it, with a button that opens that setting
    through `settingsJump`.
  - Local off, or no library: nothing.
  - `analysed >= needed` and still no shelves (a library where no band reaches 25 and no seed works): nothing.
- **The mix page.**
  - A *Flow order* control (mix order / flow order; a two-state segmented control or a menu, whichever fits the
    header) for every mix except `similar` and `flow`, which are already in flow order (no control). It reloads
    the pages with `order: "flow"`. Kept for the session per mix id; not a setting.
  - Empty states from `reason`: `seed_not_analysed` ("This track hasn't been analysed yet. Its mix appears once it
    has."), `analysis_off` (the same need, with the `settingsJump` button to *Analyse library*), `too_few` ("Not
    enough tracks sound like this one yet."). Keep T45's gone state for a null reason with `track_count == 0` and
    for the gone error. An empty similar page still has its header (the title from `parts.track`).
  - *Save as playlist* names a similar or flow mix from its title, as the other kinds.
- **The reshuffle hour** in Local's Settings card (`LocalSourceBody.svelte`): "Mixes reshuffle at" with an hour
  picker (0–23, shown in the user's locale and clock style through `Intl` with `i18n.locale`), writing through
  `api.localMixesDayStart` and reading `Config.local.mixes_day_start_hour`. Add it to `settingsIndex.ts` so search
  finds it (reshuffle, daily, mixes).
- **Local card tints** (owner, 2026-11-27): local album and artist cards (`LocalAlbums`, `LocalArtists`,
  `LocalArtist` and anywhere else a `MediaCard` shows local art) take their cover's colour on hover, as TIDAL's do:
  `MediaCard` passes `local: true` to `coverTint` for `local:` art. TIDAL cards are unchanged; forced colours still
  remove the tint.
- **Phone remote:** the sound shelves listed with the other mixes on its *Mixes* page (`local_sound_mixes` is
  allowlisted), their titles from the remote's `mixTitle`, and the same empty-state wording on its mix page. No
  flow-order control and no row menu entry on the phone.
- **Rules:** semantic tokens only, no mode branching; width-driven layout in CSS; `viewCache` loads inside
  `untrack`, and writes invalidate what they change; every string through `t()` with notes, added to every locale as
  M5 did (machine drafts), `check.mjs` at 0 errors and no more than 219 warnings; icons as inlined Lucide paths;
  `DESIGN.md` updated (the sound carousel, the analysing row, the flow control, the empty states).
- **Provisional numbers** (owner, 2026-11-27): the backend's thresholds are defaults to be tuned. The UI must
  not repeat them as constants of its own: take `needed` from the DTO, never write "100".

### Tests

The merged kinds (`mixTitle` for `similar` with and without a title and for each band, both copies); the row menu
entry (local tracks only, opens `similar:<id>`) and the now-playing entry; Home's composition with sound shelves
(their place, the heading, the order sent), the analysing row in each state (on and under `needed`, off with the
jump, Local off, `analysed >= needed` with none) and its re-read on `local_analysis_changed` (throttled) and
`local_mixes_changed`; the mix page's flow control (absent for `similar` and `flow`, reloads with `order: "flow"`,
kept per id), each `reason`'s empty state and T45's gone state still working; the reshuffle hour (reads the config,
writes through `api.localMixesDayStart`, found by settings search); `MediaCard` asking `coverTint` with
`local: true` for local art and not for TIDAL's; the remote's titles and Mixes page.

### Gates

`npm --prefix ui run check`, `npm --prefix ui test`, `npm --prefix ui run build`,
`node scripts/i18n/check.mjs`, `node --test scripts/i18n/i18n.test.mjs`. (No Rust changes; if any slipped in, run the
Rust gates too.)

---

## T49 — external SSDs beside playback (local + app)

**Scope:** `crates/oxitide-local/src/volume/` (`mod.rs`, `windows.rs`, `linux.rs`: the strict class and its
reads), `crates/oxitide-app/src/analysis/rules.rs` (`same_drive_yields`) and its tests, `crates/oxitide-app/src/perf.rs`
and `scripts/perf/` (one recorded field, below), `crates/oxitide-local/Cargo.toml` only if a `windows` feature is
missing, `docs/agents/{app-shell,perf}.md`. **Not** `ui/`, `commands.rs`, `main.rs` or `remote/` (T50 runs in
parallel). `VolumeKind` and the folder badge stay as they are. Do not edit
`notes/2026-11-27-linux-native-v2-checks.md`: list what belongs there in the report and it is added on merge.
Spec: V2-D28; the owner's decisions of 2026-11-27 above ("Thunderbolt and eSATA").

**Read first:** this plan's "As landed (T47)" (the drive classification, the yield, S16's three runs, "Untested")
and "As landed (T43)" (decided (2) and (3): which yields abandon the file in flight, the same-drive rule);
`volume/windows.rs` (how `BusType` is read today, on a handle opened with no access rights), `volume/linux.rs` (the
sysfs walk, the `Sysfs` trait, virtual devices over their disks), `analysis/rules.rs`; `docs/agents/app-shell.md`
"Local analysis and AutoMix's stored measures"; `docs/agents/perf.md` S16.

### What to build

- **Why.** The same-drive yield exists so a second reader does not starve playback's read-ahead on a slow disk.
  An external SSD is not slow: a USB or FireWire disk with no seek penalty is read beside playback, as an internal
  one is.
- **The strict class learns the seek penalty.** Beside the bus, read whether the disk incurs a seek penalty.
  - Windows: `IOCTL_STORAGE_QUERY_PROPERTY` with `StorageDeviceSeekPenaltyProperty` / `PropertyStandardQuery` →
    `DEVICE_SEEK_PENALTY_DESCRIPTOR.IncursSeekPenalty`, on the same no-access handle (say if it needs more, and
    what). A query that fails or returns a short or mismatched descriptor is "unknown".
  - Linux: the disk's `queue/rotational` (`0` = no seek penalty), found through the same walk as `removable`
    (a partition's parent disk; a virtual device only when every disk under it reads `0`). Missing or unreadable
    is "unknown". Many USB bridges report `1` for an SSD; that yields, the safe side.
- **The rule.** Read beside playback (no same-drive yield): `Internal` as now, and an external disk on **USB or
  1394** whose media is not removable and which reports **no seek penalty**. Still yields: a USB/1394 disk with a
  seek penalty or an unknown answer; SD and MMC (their cards report no seek penalty and are slow at a second
  reader); removable media, optical, network and `Unknown`. Model it in the class (a variant or a field, your
  choice; say which and why), and keep `same_drive_yields` a pure function over it with a test per case.
- **S16 records the class.** The S16 runs record the playing files' drive class (and the seek penalty answer)
  in the run's output, so an `S16-local` run on an external SSD says it was one. No new budget.
- **Docs.** `app-shell.md` (the rule, the bridges that cannot answer), `perf.md` (the recorded field, and how to run
  `S16-local` / `S16-local-off` from an external SSD for the owner's comparison).

### Tests

The rule (internal; USB/1394 fixed with no seek penalty → read; with a seek penalty, unknown, removable media, SD,
MMC, network, unknown class → yield); the Windows descriptor's parsing from recorded bytes (no penalty, penalty,
short buffer, wrong version/size) and a test that checks the property id and descriptor layout against the system
headers, as T47's bus test does; the Linux reads over `Sysfs` fixtures (a USB partition on a `0` disk, a `1` disk, a
missing file, dm over two disks one of which is rotational); `node --test scripts/perf/check.test.mjs` for the
recorded field. Linux: type-check it as T47 did (a cross `cargo clippy --all-targets --target
x86_64-unknown-linux-gnu`) if the stand-ins are still available; say what ran.

### Gates

`cargo metadata --locked`, `cargo fmt --all -- --check`, `cargo test --workspace --no-fail-fast`,
`cargo clippy --workspace --all-targets -- -D warnings` (and the app crate's with
`--features release-identity`), `node --test scripts/perf/check.test.mjs`. No UI change: if any slipped in, run the
UI gates too.

---

## T50 — the owner's follow-ups on T48 (ui + app)

**Scope:** `ui/`: `views/Home.svelte` and `lib/homeCompose.ts` (the analysing row), `lib/localMixes.ts` and
wherever a mix card's Play loads a mix (the order), `views/LocalMix.svelte` (the re-read), a new clock helper in
`lib/`, every `Intl.DateTimeFormat` / `toLocaleTimeString` that shows a clock time (today
`settings/LocalSourceBody.svelte`, `historyTime.ts`, `NoticeArea.svelte`, `settings/LibraryBackups.svelte`; find any
other), `api.ts`, locales and notes, `ui/design/DESIGN.md`, `docs/agents/ui.md`. `crates/oxitide-app`: one command
for the system clock (a module of its own, `commands.rs`, `main.rs`, `remote/rpc.rs`'s `NOT_EXPOSED`), `Cargo.toml`
for a `windows` feature if needed, `docs/agents/app-shell.md`. **Not** `oxitide-local` or `analysis/` (T49 runs in
parallel). Do not edit `notes/2026-11-27-linux-native-v2-checks.md`: list what belongs there in the report.
Spec: V2-D15; the owner's decisions of 2026-11-27 ("later") above.

**Read first:** this plan's "As landed (T48)" (Home's row, `createThrottledRead`, `mixOrder.ts`, the empty states,
the reshuffle hour, "Untested") and "As landed (T46)" (`local_sound_mixes`' `analysed` and `needed`, `reason`);
`docs/agents/ui.md` (Home, page data cache); `docs/agents/app-shell.md` (sync vs async commands, the remote's
classification). Code: `lib/analysisStatus.svelte.ts`, `lib/throttledRead.ts`, `lib/mixOrder.ts`,
`lib/localMixes.ts`, `views/LocalMix.svelte`, `views/Home.svelte`.

### What to build

- **The unreachable count.** When nothing is left to analyse and `analysed < needed`, the "N of M" row is replaced
  by one that does not wait: "Mixes by sound need at least {needed} analysed tracks." with the count the library
  reached (or better wording; whole sentences, ICU plural). "Nothing left": the analysis status
  (`analysisStatus`) has no track still due: every track analysed or failed, and none waiting on an away drive (a
  drive that comes back can still add tracks; keep "N of M" then). Check that `local_sound_mixes`' `analysed` and
  the status's counts measure the same thing, and say what you based the condition on. *Analyse library* off is
  unchanged. `needed` stays from the DTO, never a constant.
- **Play in the chosen order.** A mix card's Play (Home's shelves, the sound carousel, anywhere `localMixes.ts`
  loads a mix to play) uses `mixOrderFor(id)`, so a mix set to flow order on its page plays in flow order from its
  card too, for the session. Mixes without two orders (`hasMixOrders`) are unchanged. The phone keeps mix order
  (the choice lives in the desktop's memory); say so in `ui.md`.
- **The similar page fills itself.** An empty sound mix page (`similar` or `flow`, with a non-null `reason`) re-reads
  on `local_analysis_changed` through `createThrottledRead` (at most one read in flight, at most every 5 s, the
  last event not lost), and on `local_mixes_changed`. Once the page has rows it stops: a filled page is never
  reordered under the user. Unsubscribe when the page goes.
- **The system clock.** A command (async; `NOT_EXPOSED`: the phone shows its own clock) answers the OS's 12- or
  24-hour choice, or null when it cannot be read. Pure parsers over recorded strings, the OS reads behind them:
  - Windows: `GetLocaleInfoEx(LOCALE_NAME_USER_DEFAULT, LOCALE_SSHORTTIME)` (the user's short time, what the
    taskbar clock shows): `H` → 24-hour, `h` → 12-hour, text inside `'…'` quotes ignored.
  - Linux: `newlocale(LC_TIME_MASK, "", …)` + `nl_langinfo_l(T_FMT, …)` (no `setlocale`: the process is
    threaded): `%H`, `%k`, `%R`, `%T` → 24-hour; `%I`, `%l`, `%r`, `%p` → 12-hour. Then GNOME's own setting:
    `dconf read /org/gnome/desktop/interface/clock-format` answers `'12h'` / `'24h'` only when the user set it
    (empty at the default), and then wins. A missing `dconf` or no answer within a second is skipped, off the
    async runtime's workers.
  - The UI reads it at startup and again when the main window gains focus (a Windows setting changed meanwhile);
    no polling. Until it answers, and when it is null, times use the language's default as now.
- **One helper for clock times.** A `lib/` helper adds the choice to a format's options (24-hour:
  `hourCycle: "h23"`; 12-hour: `hour12: true`, so a locale keeps its own 12-hour style, e.g. Japanese `h11`), and
  every place that shows a clock time uses it: the reshuffle hour, History's times, notice and backup timestamps,
  and any other you find. The language still decides the words, the separators and the AM/PM text. Dates are
  unchanged.
- **Rules:** semantic tokens only; strings through `t()` with notes, in every locale (machine drafts);
  `check.mjs` at 0 errors and at most 219 warnings; `api.ts` mirrors the command; `DESIGN.md` for the new row.

### Tests

The row's states (under `needed` with tracks still due → "N of M"; nothing left and under `needed` → the new row;
tracks waiting on an away drive → "N of M"; off → unchanged; enough → none); Play from a card with flow order chosen
(loads with `order: "flow"`), without (mix order), and a `similar` card (unchanged); the empty page's re-read
(throttled, both events, stops once it has rows, unsubscribed on leave); the parsers (Windows `HH:mm`, `H:mm`,
`h:mm tt`, a quoted `'h'`; glibc `%r`, `%T`, `%H:%M:%S`, `%I:%M:%S %p`, `%l`, empty; dconf `'12h'`, `'24h'`, empty,
garbage); the helper (en with 24-hour → `16:00`, midnight `00:00`; en-GB with 12-hour → `4:00 pm`-style; ja with
12-hour keeps its style; null → the locale default) and each call site using it; the command classified in
`NOT_EXPOSED`. Linux: type-check as T47 did if the stand-ins are available; say what ran.

### Gates

`cargo metadata --locked`, `cargo fmt --all -- --check`, `cargo test --workspace --no-fail-fast`,
`cargo clippy --workspace --all-targets -- -D warnings` (and the app crate's with
`--features release-identity`), `npm --prefix ui run check`, `npm --prefix ui test`, `npm --prefix ui run build`,
`node scripts/i18n/check.mjs`, `node --test scripts/i18n/i18n.test.mjs`.

---

## T51 — the owner's follow-ups on T49 and T50 (app + ui)

**Scope:** `crates/oxitide-app`: `analysis/` (the status, the rule, the drive lookup), `system_clock.rs`, the config
(`[local]`), `sources/local.rs` (`LocalRootDto`, the local roots command), `commands.rs`, `main.rs`, `remote/rpc.rs`
(`NOT_EXPOSED`), `perf.rs` and `scripts/perf/` (the `drive` row); `crates/oxitide-local` only for a read the job
needs (say why); `ui/`: `lib/homeCompose.ts` / `lib/follow.ts` (the unreachable row), `analysisStatus.svelte.ts`,
`settings/LocalSourceBody.svelte` and `LocalFolderList.svelte` (the progress line, the per-drive switch),
`settingsIndex.ts` if the switch should be found by Settings search, `api.ts`, locales and notes,
`ui/design/DESIGN.md`; `docs/agents/{app-shell,ui,perf}.md`. Do not edit
`notes/2026-11-27-linux-native-v2-checks.md`: list what belongs there in the report.
Spec: V2-D28, V2-D15; the owner's decisions of 2026-11-27, evening, above.

**Read first:** this plan's "As landed (T49)" and "As landed (T50)" (both in full), "As landed (T47)" (the strict
drive class, the away count) and "As landed (T43)" (decided (4): a file error on a connected drive vs a gone
file, deferred 10 min; decided (7) and (9): what "N of M" counts). Code: `analysis/rules.rs`, `analysis/service.rs`
(`look_up_drive`, `away_count`, `status`), `system_clock.rs`, `lib/follow.ts` (`nothingLeftToAnalyse`),
`LocalSourceBody.svelte`, `LocalFolderList.svelte`, the config's `[local]` section and how its sync writers work
(`docs/agents/app-shell.md`, sync vs async commands; settings read-modify-write the whole config).

### What to build

- **Missing files count.** A track whose file is gone (no file on a connected drive, or no location left at
  all) can never be analysed until it is rescanned or forgotten, yet it is neither analysed, failed nor away, so
  Home's unreachable row never shows. `AnalysisStatus` gains `missing`: the tracks still due whose file is not
  there although their drive is connected (or that have no location). Find out how the job and the index see
  such a track today (the 10-minute deferral, what a rescan does to its location, *Forget missing*) and base the
  count on that; say what you based it on. It is cheap: read with the other counts, not per file on every tick.
  - `nothingLeftToAnalyse` counts `analysed + failed + missing >= total` (with `away == 0` and the rest as now).
  - Settings' progress shows the number as it shows `away` ("{count} tracks' files are missing", whole
    sentence, ICU plural, better wording welcome), and points at *Forget missing* or a rescan.
  - A file that comes back (a rescan finds it) leaves the count on the next read.
- **GNOME's clock only in GNOME.** `dconf`'s `clock-format` is asked only when `XDG_CURRENT_DESKTOP` (a
  colon-separated list, e.g. `ubuntu:GNOME`) names GNOME, case-insensitively; otherwise the locale's format
  decides. A pure function over the variable's value, tested (`GNOME`, `ubuntu:GNOME`, `KDE`, unset, empty).
- **Read an external disk beside playback by hand.** Some USB bridges do not pass on the seek penalty, or call an
  SSD rotational, so an external SSD can yield for nothing.
  - **Which drives:** only `ExternalDisk(Incurs)` and `ExternalDisk(Unknown)`. `ExternalDisk(None)` and `Internal`
    are already read beside playback; `Removable` (cards, sticks), `Network` and `Unknown` stay as they are and get
    no switch.
  - **Stored:** in `[local]`, the stored `VolumeId`s of the drives the user marked (default empty; a `[local]`
    written before it reads as empty). One mark per drive, not per folder: two folders on one drive share it. A
    drive that is away keeps its mark.
  - **The rule:** `same_drive_yields` takes the mark: a marked `ExternalDisk(_)` does not yield; a mark on any other
    class changes nothing. Still a pure function, with a test per case. The job reads the marks where it looks the
    playing drive up, without a config read per tick beyond what it does now.
  - **Command:** a sync config writer (in `SYNC_COMMANDS` with its reason, `NOT_EXPOSED`) that sets or clears the
    mark of one volume; it refuses a volume whose class is not `ExternalDisk(Incurs | Unknown)` only if that can be
    checked cheaply, else it stores it (the rule ignores it). Changing a mark takes effect from the next pick (say
    whether a file in flight is affected).
  - **The folders' DTO:** each local root says whether its drive can take the mark and whether it has it (the class
    is a blocking storage query: keep it off the main thread and off runtime workers, as the roots command does
    today; say what it costs per folder). Away drives: no switch shown, mark kept.
  - **UI:** in the folder list on Local's Sources card, a folder on such a drive gets a control to read it while
    music plays from it, with a short explanation (the drive does not say it is an SSD; turn it on if it is one).
    Toggling it on one folder updates every folder on that drive. Semantic tokens only, `t()` with notes, every
    locale (machine drafts), `DESIGN.md`.
  - **S16:** the `drive` row says whether the mark was set (`marked`), and `same_drive_yields` reflects it;
    `check.mjs` lists it beside `drive_class`.
- **No change** to the stats' 12-hour hour marks, or to the rule for virtual volumes over several disks.

### Tests

The missing count (a track whose file was deleted from a connected drive; one whose location a rescan removed;
a file that comes back; an away drive's tracks counted as away, not missing); `nothingLeftToAnalyse` with missing
tracks; Settings' line; the desktop check (the five values); the rule with and without the mark for every class;
the config's default and an old `[local]`; the command (set, clear, two folders on one drive); the DTO's two
fields; the switch (shown for an external disk that seeks or does not say, not for an SSD that says so, a card, an
internal drive or an away drive; toggling calls the command and updates both folders on one drive); the `drive`
row's `marked`; `node --test scripts/perf/check.test.mjs`. Linux: type-check as T49 and T50 did if the stand-ins
are available; say what ran.

### Gates

`cargo metadata --locked`, `cargo fmt --all -- --check`, `cargo test --workspace --no-fail-fast`,
`cargo clippy --workspace --all-targets -- -D warnings` (and the app crate's with
`--features release-identity`), `npm --prefix ui run check`, `npm --prefix ui test`, `npm --prefix ui run build`,
`node scripts/i18n/check.mjs` (0 errors, at most 219 warnings), `node --test scripts/i18n/i18n.test.mjs`,
`node --test scripts/perf/check.test.mjs`.
