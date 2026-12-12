# OxiTide — AutoMix2 (planned, phrase-aware transitions with a measured smoothness score)

- **Status:** Draft for the owner (research branch `research/automix2`); implementation per
  `plans/2026-12-12-automix2.md`
- **Date:** 2026-12-12
- **Owner:** V
- **Research:** `plans/notes/2026-12-12-automix2-research.md` (cited as R§n)
- **Parents:** `2026-10-08-oxitide-track7b-automix-design.md` (AutoMix, AM-Dn),
  `plans/2026-10-08-track7b-2-transition-styles.md`, `plans/2026-11-24-v2-m6-analysis-mixes.md` (T42)

---

## 1. Purpose and outcome

AutoMix is a good safety net but mostly sounds like a fade: it only sees the last ~26 s and the first
20 s, overlaps at most 12 s, rarely beat-matches, and knows nothing of bars, phrases, sections or
vocals (R§1). AutoMix2 is a **separate, experimental transition engine** that plans each transition
from whole-track maps, the way the research says good transitions are made: **choose musically right
cue points, align beats only when it will be right, keep the energy constant, keep one bass and one
lead voice at a time, and pick the technique per pair** (R§5). It works the same for TIDAL and local
playback, keeps AutoMix as the stable choice and the control, and comes with a **scorecard** that
measures every transition, in the lab and in the app, calibrated against the owner's blind ratings.

**Success =** with AutoMix2 off, every existing test and behaviour is unchanged; in the lab, AutoMix2
beats AutoMix (Auto style) on the calibrated score for most pairs of the owner's library and of a
genre-diverse CC corpus; the owner's blind sessions prefer AutoMix2; the live smoke (§10) records
keep/tune verdicts.

## 2. Scope

**In:** whole-track maps (beats, downbeats, bars, phrases, sections, edges, loudness, vocal
activity, partials), for Local (library analysis job) and TIDAL (downloaded cache file); the planner;
the recipe library; the mixer (isolator EQ, filters, echo, outgoing-track glide, loops); the
scorecard; an offline lab; Python research tools; engine integration; settings and readout; the
replay lab for AutoMix2.

**Out (for now):** stem separation (R§3.3, owner call R§6); pitch shifting / key change; reordering
the queue for flow; learned (end-to-end) transition generation; casting (the engine is bypassed).

## 3. Decisions

| ID | Decision |
|---|---|
| AM2-D1 | **Separate feature.** `CrossfadeSettings` gains `automix2: bool` (default false) and `automix2_intensity: Subtle \| Balanced \| Bold` (default Balanced). Crossfade stays the master switch (`duration_ms > 0`) and its length is AutoMix's fallback. With AutoMix2 on, a transition whose two maps are ready is planned by AutoMix2; otherwise AutoMix (v1) plans it as configured. `automix.rs` and `automix_v1.rs` do not change; AutoMix2 lives in `crates/oxitide-audio/src/automix2/`. |
| AM2-D2 | **Pure Rust in the app.** Neural inference only through `rten` (pure Rust, the `beat-this` crate's backend). Python only in `scripts/automix2/` research tools (venv gitignored), never shipped. No C/C++ (owner, 2026-12-12). |
| AM2-D3 | **Track maps.** One whole-track analysis per track (`automix2::TrackMap`, §5), versioned on its own (`MAP_VERSION`). Local: computed by the library analysis job beside AutoMix's measures and stored in `local.db`. TIDAL: computed from the downloaded cache file on a background thread when a track becomes current or next, kept in memory and in the cache folder (`automix2/`, evicted with its cache entry). Computed on this machine only: the rule "never fetch tempo or beat data" holds. |
| AM2-D4 | **Beats and downbeats from Beat This!** (`beat-this` crate, MIT, small or final model chosen by the lab on accuracy vs CPU; R§3.1). The DSP tracker in `automix.rs` stays AutoMix's. Beat confidence per region gates every beat-dependent recipe. |
| AM2-D5 | **Cue points are musical.** Exits and entries sit on downbeats; phrase and section boundaries are strongly preferred; the exit lies in the outgoing track's last section or outro (not its body, within the intensity's limit); the entry in the incoming intro (skipping into it only within the limit); never across a vocal phrase or into an energy hole (R§5.1). |
| AM2-D6 | **Recipe library** (§6): Phrase Blend, Cut on the One, Echo Out, Filter Hand-off, Beat Segue, Long Fade, Loop Extension, Gapless; AutoMix (v1) as the fallback. The planner picks recipe, cue points and length per pair from measured properties (R§5.6). |
| AM2-D7 | **Only the outgoing track is retimed.** It glides to the incoming tempo (pitch kept) over the phrase before and into the overlap; ±6 % by default, ±8 % Bold, 2:1 / 1:2 relations allowed; listeners tolerate far more on a slow ramp (Ishizaki 2009, R§3.4). The incoming track plays at its own tempo and pitch and is bit-perfect again once the overlap ends. |
| AM2-D8 | **Mixer** (§7): per deck a DJ-style 3-band isolator (complementary crossovers, flat when all bands are at unity), resonant HP/LP filters, gain; on the outgoing deck a tempo-synced echo, the glide and bar loops; a look-ahead limiter on the sum, only inside overlaps. One deterministic renderer for the engine and the lab. |
| AM2-D9 | **Scorecard** (§8): measures on the axes meter, timbre, pitch, volume, abruptness (Medina-Gray) plus vocals, content, energy holes and stretch, each from a published result (R§4.2); a composite whose weights are fitted to the owner's blind ratings (R§4.4). Computed in Rust, used by the planner's verify step, logged with every AutoMix2 transition, and reported by the lab. |
| AM2-D10 | **Engine path = AutoMix's path, generalised** (§9): the FIFO hold-back is sized by the plan (within a byte budget), the outgoing deck is rendered on a helper thread when the tail is final, the incoming deck's automation runs on the worker, and a late or failed render falls back to AutoMix's plan. |
| AM2-D11 | **Variety.** The planner remembers the last three recipes and prefers a different one when its score is within a margin (R§2.1: repeated techniques get noticed). |
| AM2-D12 | **Same-album gapless still wins** (`skip_same_album`), and a detected continuous recording (live album, DJ mix: no gap at either edge, the beat continuing across) plays gapless. |
| AM2-D13 | **Vocal activity** from a small CNN we train offline (Python, CC data, HTDemucs as teacher) and run on `rten`; a DSP estimate until it exists. |
| AM2-D14 | **Format changes follow AutoMix (AM-D16):** shared output keeps the device and resamples; exclusive output reopens, with the outgoing deck converted to the new rate, or the plan limits itself to recipes with little overlap. |
| AM2-D15 | **The lab writes audio to disk; the app never does** (PM-D2 unchanged). The lab is a dev-only binary over local files and the cache folder. |

## 4. Intensity

| | Subtle | Balanced (default) | Bold |
|---|---|---|---|
| Longest overlap | 8 bars / 12 s | 16 bars / 30 s | 32 bars / 60 s |
| Outgoing cut beyond its outro / fade | none | up to its last section (no chorus) | up to its last 2 sections |
| Incoming intro skipped | silence + 2 bars | silence + an ambient or beat-only intro, ≤ 16 bars | ≤ 32 bars |
| Tempo glide | ±4 % | ±6 % | ±8 % (2:1 allowed in all) |
| Echo Out / Filter / Loops | Filter only | all, as bridges | all |

## 5. Track maps (`automix2::map`)

Analysed from the frames playback decodes (gapless, no ReplayGain, no DSP), so positions line up with
the engine (as `analysis::analyze_file`):

- **Beats:** times (s), downbeat flags, per-beat activation strength; derived tempo curve (local
  IBI), bar list (4/4 assumed; 3/4 when downbeats say so), confidence per bar (activation strength
  × IBI regularity).
- **Per beat** (a beat is the unit everywhere): loudness (BS.1770 K-weighted mean square, dB),
  band energies (sub < 60, low 60–200, low-mid 200–800, mid 0.8–2.5 k, high > 2.5 kHz), onset
  strength, chroma (12), MFCC (13), vocal probability, the ~12 strongest partials (frequency,
  amplitude) for roughness.
- **Structure:** novelty over a bar-synchronous self-similarity matrix (MFCC + chroma + loudness +
  onset + vocal), boundaries snapped to downbeats; phrase grid (4 / 8 / 16 bars) aligned to them;
  per section: energy, vocal coverage, rhythm steadiness, "is outro-like" / "is intro-like"
  (sparse, falling or rising energy, no vocals, rhythm-only).
- **Edges:** first and last audible frame; opening type (cold, beat intro, ambient, vocal first,
  fade-in); ending type (fade-out, hard stop, ring-out, sparse, beat outro, loopable); body loudness.
- **Summary:** integrated loudness, tempo, steadiness (IBI CV), beat confidence, vocal coverage.

Size: ~500 beats × ~40 numbers, quantised: tens of KB per track. Validated with `is_valid` (finite,
in range, sizes) like `StoredMeasures`. A map whose duration differs from the decoded tail by more
than 0.5 s is not used for that side (as `STORED_LENGTH_TOLERANCE_S`).

## 6. Planner (`automix2::plan`) and recipes

**Candidates.** Exits: downbeats of the outgoing track's last part (within the intensity's cut, before
its ending decays), weighted by boundary strength (section > phrase > bar). Entries: the incoming
track's first audible downbeat and its phrase/section boundaries within the intensity's skip. Lengths
in bars (4, 8, 16, 32) for beat recipes, seconds for the others. Recipes filtered by preconditions.

**Cost** of a candidate = Σ wᵢ · penaltyᵢ, the penalties being the scorecard's terms **predicted from
the maps** (§8): loudness continuity, low-end clash, vocal overlap and cut vocal phrases, predicted
roughness, beat risk (1 − confidence, tempo drift), glide size (Ishizaki's discomfort function),
content cut, energy hole, timbral contrast of the overlap, a variety penalty. Initial weights by hand
from the research; then fitted to the owner's ratings.

**Verify.** The best candidates are rendered (outgoing deck + the incoming head) and scored; the first
that passes the gates (no vocal clash > 1 s, no energy hole > 1 beat, beat phase error < 15 ms when
beat-matched) is used, else the next, else AutoMix (v1).

| Recipe | When | Shape |
|---|---|---|
| **Phrase Blend** | both regions steadily beat-tracked (confidence ≥ floor), tempo within the glide (or 2:1) | Glide the outgoing to the incoming tempo, beats aligned. The incoming enters on a phrase start, loudness-matched, lows killed, mids down; at the next phrase boundary (or the strongest downbeat near the middle) **bass swap within one beat** if both basses hit, else a 1-bar low crossfade; outgoing mids/highs fade over the rest; outgoing mids ducked before the incoming vocal. 8/16/32 bars. |
| **Cut on the One** | strong section start in the incoming (first downbeat after a count-in, a chorus), tempos within the glide | The outgoing plays to a phrase end; the incoming starts exactly on the next downbeat of the outgoing grid; ≤ 1 beat of the outgoing's decay under it, lows cut. |
| **Echo Out** | outgoing rhythmic, pair not beat-matchable | On the outgoing's last chosen downbeat its dry signal cuts (⅛ beat) into a tempo-synced echo (½ or ¾ beat, feedback ~0.5, rising HP in the loop) decaying over 2–4 bars; the incoming starts on its own first downbeat under the echo. |
| **Filter Hand-off** | no steady beat on one side, harmonic clash predicted, mellow material | Outgoing low-pass sweep down while the incoming rises through a high-pass sweep down, equal loudness, 4–12 s. |
| **Beat Segue** | outgoing ends with a hard stop, ring-out or sparse ending worth keeping | Let it play; the incoming's first downbeat lands on the outgoing's next beat once its ending has decayed ~16 dB (≤ 8 s), keeping the pulse across the gap. |
| **Long Fade** | ambient, classical, rubato, fade-out into a slow intro | Equal-loudness (not equal-power) fade in the outgoing's fade and the incoming's intro, slight tilt (outgoing darker, incoming brighter), shortened when roughness is high. |
| **Loop Extension** | a Phrase Blend whose outgoing outro runs out early | Repeat the outgoing's last clean bar(s), spliced on bar lines, under the incoming. |
| **Gapless** | same album (setting) or a continuous recording | No transition. |

## 7. Mixer and renderer (`automix2::mix`, `automix2::stretch`)

- **Script:** a `TransitionScript` holds the timeline (output time ↔ outgoing position ↔ incoming
  position), the outgoing time map (glide, loops), the incoming start offset, and automation lanes
  per deck (gain, low/mid/high, HP/LP cutoff, echo send/feedback), piecewise-linear in beats, rendered
  per sample with smoothing (no step clicks).
- **Isolator:** two complementary Linkwitz–Riley crossovers (~200 Hz, ~2.5 kHz); the bands sum back
  to the input (all-pass phase) at unity, so a deck at unity sounds unchanged. Kill depth −40 dB.
- **Filters:** state-variable HP/LP, 12 dB/oct with mild resonance, cutoff swept exponentially.
- **Stretch:** a pure-Rust phase vocoder with identity phase locking and transient handling (Roberts &
  Paliwal: best overall on music), streaming with a time-varying ratio; or a Signalsmith Stretch port
  if the lab's shoot-out prefers it (R§3.4). Applied to the outgoing deck only.
- **Echo:** delay line (½ or ¾ beat), feedback with a one-pole HP rising over the tail.
- **Limiter:** look-ahead (5 ms), only while both decks sound; unity otherwise.
- **Identity:** after the overlap the incoming samples pass through unchanged (bit-exact; tested).

## 8. Scorecard (`automix2::score`)

Computed on a rendered transition with each deck's processed signal known separately (the renderer
keeps them), over the transition window ± 8 s:

| Term | Measure | Axis |
|---|---|---|
| `loud_dip_lu`, `loud_bump_lu` | Momentary loudness (BS.1770, 400 ms, 100 ms hop) vs the line from the outgoing body to the incoming body: largest dip below and bump above, LU | volume |
| `low_clash` | ∫ min(low-band power A, B) / mean low power, seconds of "two basses" | pitch/timbre |
| `beat_phase_ms`, `flam` | Onset-envelope lag between the decks while both sound; share of strong onsets with a partner 15–60 ms away | meter |
| `roughness_x` | Cross-roughness (Plomp–Levelt over the strongest partials per ⅛ beat) between the decks, weighted by both levels, minus each track's own | pitch |
| `vocal_clash_s`, `vocal_cut` | Seconds both decks sing above −12 dB; a vocal phrase of the outgoing faded mid-way | vocals |
| `novelty_z` | Novelty peak (checkerboard on an MFCC + chroma SSM) at the transition vs the songs' own section changes | abruptness |
| `jerk` | Mean jerk of the MFCC-embedding trajectory through the transition vs the songs' own (Williams 2024) | timbre |
| `energy_hole_s` | Time the loudness sits > 10 LU under both bodies | volume |
| `cut_s` | Body seconds dropped (outgoing after its exit, incoming before its entry; silence and fades not counted) | content |
| `stretch_cost` | Ishizaki discomfort × seconds stretched | artefacts |

**Composite:** `score = 100 · σ(b − Σ wᵢ · zᵢ)` over standardised terms; weights first by hand, then
fitted to the owner's pairwise preferences (R§4.4). The lab reports every term, so a verdict can
always be traced to a cause.

## 9. Engine integration

- **Analysis service.** `Engine::set_map_source` (the app's `MapSource`, like `MeasureSource`:
  answers from memory on the worker). Local maps come from the library job; TIDAL maps from a
  background analyser that decodes the committed cache file of the current and next track (normal
  thread priority, never raised; yields like the analysis job).
- **Planning.** When the next track is known and both maps are ready (normally minutes before the
  end), the worker asks for a plan on a helper thread and sizes the FIFO hold-back to the plan's
  exit (bounded by a byte budget: hi-res tracks get shorter maximum overlaps). A queue edit re-plans.
- **At the outgoing decoder's end** (the FIFO is the whole tail): check the map length against the
  tail, render the outgoing deck on a helper thread, write the preroll as the outgoing track's own
  audio (`write_responsive`), and hand over a `Handoff` carrying the rendered deck and the incoming
  automation. The incoming stream skips to its entry; the worker applies the incoming automation and
  mixes the outgoing deck in, as `Tail::mix_into` does now. A render not ready in time, a map
  mismatch or a failed verify → AutoMix's plan (its late-fallback path).
- **Reports.** `TransitionReport` gains an `automix2` block (recipe, cue points in bars, overlap,
  glide %, the scorecard and why the recipe was chosen); one log line per transition with the same.
- **Bit-perfect.** `dsp_stages` lists "AutoMix 2" during the overlap only.
- **Replay lab.** The last capture can be re-rendered as AutoMix (any style) or AutoMix2.

## 10. Lab, research tools, and evaluation

- **Lab** (`cargo run -p oxitide-audio --example automix2-lab --release -- …`): `analyze` (maps),
  `render` (pairs × systems → FLAC + script JSON), `score` (scorecard CSV/JSON), `report`.
  Systems: AutoMix Classic 6 s, AutoMix Auto, AutoMix2 at each intensity, a hard cut (anchor).
- **Python tools** (`scripts/automix2/`): Beat This! reference (validates the Rust port's beats),
  HTDemucs vocals (labels and the CNN's teacher), OpenL3 / AudioIC cross-checks, the rating page and
  its local server, the calibration fit.
- **Corpus:** pairs from the owner's library (pop, hard rock, rock, psych, punk, metal, dance, film;
  44.1–192 kHz), the TIDAL cache, and a genre-balanced MTG-Jamendo subset (electronic, hip-hop,
  jazz, classical, folk, ambient).
- **Blind sessions** (owner, ~20 min each): multi-stimulus trials with hidden repeats and a "mark the
  change" tap; session 1 calibrates the score, session 2 confirms after tuning.
- **Live smoke** (owner): `plans/notes/2026-12-12-automix2-smoke.md`, per recipe keep/tune.

## 11. Testing

- Maps: synthetic click tracks and chord changes → beats, bars, boundaries; edge types on synthetic
  fades / hard stops; `is_valid`.
- Planner: synthetic maps → expected recipe, cue points on downbeats/boundaries, intensity limits
  respected, variety rule, fallback when maps are missing.
- Mixer: isolator reconstruction at unity; glide keeps beats aligned (synthetic clicks within 2 ms);
  the incoming samples after the overlap are bit-identical; no step discontinuities in automation;
  limiter is unity outside overlaps.
- Scorecard: each term on synthetic cases (a dip, two basses, flams, a consonant vs dissonant dyad,
  overlapping vocals stand-ins, an abrupt timbre change).
- Engine: AutoMix2 off → every AutoMix test unchanged (`live_plans_match_the_pre_split_planner`
  included); on with maps → an AutoMix2 report; maps missing / late → AutoMix's plan; skip, seek and
  pause inside an AutoMix2 overlap behave as in AutoMix.

## 12. Risks

- **Beat errors on live-drummer music** → flams. Mitigation: confidence gates, beat-wise warping,
  verify step, recipes that need no beat match.
- **CPU:** Beat This! ~1 s per minute of audio (M4, final model); TIDAL tracks are analysed once
  per play-ahead in the background; the small model if the lab allows.
- **Memory:** long tails of hi-res tracks; bounded by the byte budget.
- **Engine complexity:** the change rides AutoMix's tested path; AutoMix2 off is a no-op.
- **Taste:** the owner's sessions decide the weights and the intensity default.
