# AutoMix2 — research notes (2026-12-12)

- **Status:** Research in progress (branch `research/automix2`). Working notes; the design lands in
  `specs/2026-12-12-oxitide-automix2-design.md`.
- **Owner:** V
- **Trigger:** owner, 2026-12-12: AutoMix is decent but "in most cases it just sounds like a normal
  fade between songs and not the full song mixing we originally aimed for". Asked for deep
  research into mixing any two tracks smoothly across all genres, as a separate AutoMix2 (current
  AutoMix stays the stable choice and the control), for TIDAL and local playback, with a way to
  gauge smoothness beyond subjective listening.
- **Owner decisions (2026-12-12):** all the way (research, offline lab + scoring, engine
  integration as its own setting); neural models only with pure-Rust inference; Python only in
  offline research tools; no C/C++ libraries; target "Adaptive DJ" (long phrase-aligned,
  tempo-matched EQ blends when a pair fits, a short musical hand-off on a downbeat, with an
  echo-out or filter only as a bridge, when it doesn't; may cut into outros/intros); test data from
  the owner's library, the TIDAL disk cache, CC datasets, and blind rating sessions.
- **Earlier work:** `2026-10-07-automix-spike.md`, `2026-10-08-automix-transition-quality-research.md`,
  `2026-10-08-tempo-stretch-research.md`, spec `2026-10-08-oxitide-track7b-automix-design.md`,
  plans `2026-10-08-track7b-2-transition-styles.md` and `2026-11-24-v2-m6-analysis-mixes.md` (T42).

## 1. Why AutoMix sounds like a fade (from the code, 2026-12-12)

| Limit in AutoMix (v1) | Where | Effect |
|---|---|---|
| The planner sees only the held-back tail (crossfade + 14 s, ≤ 26 s) and a 20 s pre-read head | `automix::extra_hold_ms`, `AUTOMIX_HEAD_S`, `engine.rs` FIFO `target` | The mix can only happen in the last ~26 s of a track and the first 20 s of the next: no choice of musical section |
| Overlap ≤ 12 s (`CROSSFADE_MAX_MS`) | `dsp.rs` | DJ blends are 16–32 beats or more (≈ 15–30 s at 127 BPM) |
| No tempo matching; beat match only within ±4 %, drift ≤ 30 ms, overlap 4–16 beats | `MAX_TEMPO_DIFF`, `MAX_DRIFT_S` | Most pairs fall back to an unaligned fade |
| DSP beat tracker; outgoing confidence "mostly 0.00" on real rock/metal/phonk (owner smoke 2026-10-13) | `analyze_beats` | Beat matching rarely engages |
| No downbeats, phrases, sections, key, or vocal activity | — | Mix points come from the level envelope (fade start, quiet point), not the music |
| One gain law per side (equal power, Quick, or a 250 ms bass swap at the centre) | `dsp::MixShape` | No staged EQ hand-off, filters, or bridge effects |
| Plan made at the outgoing decoder's end, live, with a late fallback | `engine.rs` `run_session` | Little time for heavier analysis |

The engine's shape is still a good base: the FIFO holds the outgoing tail, the plan places a
preroll then an overlap, and `Tail::mix_into` runs on the incoming live stream. A longer hold-back,
analysis that is ready before the tail (stored for Local, computed from the downloaded cache file for
TIDAL), and a richer mixer than one gain curve per side are the main engine changes AutoMix2 needs.

## 2. Literature and systems

### 2.1 Surveys

- **Williams, Meehan, Lattner, Pauwels, Barthet, "Temporal Considerations in DJ Mix Information
  Retrieval and Generation", TIME 2025 (LIPIcs 355, CC-BY).** Three levels: transition, track
  (what's next), mix (flow). Techniques found in automatic DJ systems: beat-matched crossfades over
  fixed horizons (most systems), 3-band EQ mixing (Mosaikbox), vocal-clash avoidance (Vande Veire
  & De Bie 2018, Mosaikbox), double drop / rolling / relaxed (Vande Veire), looping out (RoboDJ),
  a looped drum roll (DJ Codo Nudo, UPF 2016), inserted samples (Lin et al., IEEE MultiMedia 2015,
  "Bridging music using sound-effect insertion"), slam/cut (Thalmann 2018, Bittner 2017), echo out
  (Thalmann, Bittner), power down (Thalmann). Two points that matter for us:
  - "the predictability arising from using the same limited transition techniques mean that
    computer-generated transitions are more likely to be identified and negatively viewed by
    listeners in repeated exposures" (Hawkins 2013). **Variety is a quality factor.**
  - "So far, no automatic DJ transition generation system has matched the performance of human
    DJs." The one learned system (DJtransGAN, Chen et al. ICASSP 2022) rated on par with
    rule-based methods.
  - Williams et al., AES AI & the Musician 2024: deep audio representations used to compute DJ
    transition properties "such as length and relative smoothness" (see §4).

### 2.2 Recent automatic DJ systems

- **Mosaikbox (Sowula & Knees, ISMIR 2024, CC-BY; code github.com/robaerd/mosaikbox), DnB.**
  - *Beat grid:* BeatNet beats → fixed 4/4 grid fitted by constrained minimisation over (first
    downbeat, tempo) (dual annealing, then a ±5 % narrow pass, then offset-only). Strict tempo
    accuracy matters for long overlaps: at 0 % tolerance their grid is exact for ~20–25 % of
    GiantSteps tracks vs 0.15–0.45 % for Böck & Davies 2020. **Lesson: a 1 % tempo error drifts
    ~0.3 s over 64 beats; long blends need a fitted grid (or beat-wise warping), not a BPM.**
  - *Structure:* Serrà et al. 2014 boundaries + Nieto & Bello 2014 labels, quantised to the
    nearest beat and moved to the nearest downbeat. Intro/outro segments penalised ×0.5 (they want
    energy; we do not, see §3).
  - *Mixability* (per beat shift, 64 beats ahead): 0.3 rhythm (drum transcription on a 12-step
    sub-beat grid, exact-match ratio) + 0.75 timbre (MFCC + flatness + "dirtiness", cosine) + 0.2
    key (semitone distance, KeyFinder) + 0.2 harmony + 0.1 spectral balance (AutoMashUpper's).
    Picking the best beat shift gave transitions at odd downbeats (7, 9, 15, 17): **cue points must
    be restricted to segment boundaries.**
  - *Mix:* loudness to −14 LUFS, pitch-shift to a compatible key, time-stretch to the previous
    tempo (≤ ±8 %), **16-downbeat transition** (8 before the excerpt end, 8 after). EQ: bass swap
    extended to the highs (Fig. 1); mids of the current song cut when timbres differ (cosine < 0.95);
    less bass cut when rhythms match. *Stems (HT Demucs):* drums removed when rhythm similarity
    < 0.95; vocals of the current song attenuated when vocals overlap > 2 s (vocal segments: −40
    dBFS silence ≥ 1 s splits, < 400 ms dropped).
  - *Listening test* (30 listeners, 1–5): AutoMashUpper 2.49, base 3.08, **+stems 3.46** (Wilcoxon,
    Holm; stems significant), +lyrics 3.03 (no gain). Listeners with DJ experience rated the weak
    baseline significantly lower.
- **DJustify (arXiv 2610.33434, 2026), pop.** An LLM (Qwen3.6-35B-A3B, local) picks cue-out/cue-in
  from a shortlist of anchors (**phrase ends, section boundaries, harmonic restarts, low-frequency
  onsets**, all on-grid), an overlap length and a technique (long blends, e.g. chorus over an
  outgoing outro, to cuts with echo/brake/backspin/filter). A **verifier** renders the plan and runs
  deterministic acoustic gates: vocal cut mid-phrase → move to phrase end; vocals collide → shorten
  or cut; silent gap / energy hole → change length or technique; early cut in A / late entry in B /
  entry stuck in B's intro → re-cue; up to four repair rounds. Vocals: their own CRNN singing-voice
  detector (Jamendo). Listening test (N = 103, 1–10, same pairs for all): **human DJ 6.7, DJustify
  5.6, Bittner-style crossfade 4.7, DJustify with Bittner cues 4.8, Mosaikbox 4.0**. Their
  strongest measured effect is **cue placement**, more than the crossfade technique; repair rarely
  changed the average but rescued rare vocal cuts. No objective metric was correlated with ratings.
- **MixWeaver (Zhou, Jiang, Zhi, Wu, McAuley, UCSD, ISMIR 2026; no preprint found).** Transition
  generation as constrained discrete optimisation over stem-level gain curves: beat, tempo, key and
  structure analysis; stem-specific candidate templates; genetic-algorithm search with alignment,
  overlap control, gain smoothness and **total-energy stability** terms; > 2,000 pairs; beat its
  ablations and a rule-based baseline in a listening study (secondary source).

- **Bittner et al. (Spotify), "Automatic Playlist Sequencing and Transitions", ISMIR 2017.**
  - ~95 % of Spotify users left plain crossfade off; an A/B test (10 % of users) with DJ-curated
    transitions on popular playlists raised daily return by 1.4 points.
  - Cue candidates: **downbeats only**, weighted toward section boundaries and "drops"; pruned so
    A's transition ends before its fade-out and in its **last 25 %**, and B's starts after its fade-in
    and in its **first 20 %**. A cost matrix over candidate beat pairs (i, j) for an n-beat overlap:
    timbre distance + chroma distance + inverse loudness (quiet regions sound "awkward and abrupt")
    + vocalness of both (overlapping vocals, cutting mid-sentence) + penalties when the region does
    not end on a drop/section boundary; each standardised to [0, 1], weighted, argmin.
  - *Render:* beats aligned; **each beat time-stretched so the tempo glides linearly from A's to
    B's** over the N beats (d_out(n) = (N−n)/N·d1 + n/N·d2; A's beat stretched by d1/d_out, B's
    by d2/d_out). B ends the overlap at its native tempo.
  - *Evaluation* (48 dance pairs ≤ 5 BPM apart, 4 professional curators, Good/OK/Bad): 64 % good,
    28 % OK, 7.6 % bad. Problems: **beats do not align 15 %** (beat-tracker errors), mid-vocals
    6.5 %, contrasting songs 4.3 %, not on downbeat 2.2 %, awkward points 2.2 %, **key clash 0 %**.
    "Beat and downbeat tracking errors were found to be the primary bottleneck."
- **Robinson & Brown, "Automated time-frequency domain audio crossfades using graph cuts", ISMIR
  2019 LBD (arXiv 2301.13380).** Beat-match, overlap 64 beats, then choose **a transition time per
  frequency bin** by a min-cut over the two STFT grids (edge weight = |A−B| at adjacent bins, after
  Kwatra et al.'s graph-cut textures), and inverse-STFT the seamed spectrogram. "Acoustically
  pleasing" on harmonically similar tracks with similar tempi; the cost function is naive. **Idea
  for us: a bass swap generalised to N bands, each switching where the two tracks differ least.**

### 2.3 What real DJ mixes look like (data)

- **Kim, Choi, Sacks, Yang, Nam, ISMIR 2020** (1,557 mixes from 1001Tracklists, mix-to-track
  subsequence DTW on beat-synchronous chroma + MFCC):
  - tempo changed **< 5 % for 86.1 %** of tracks, < 10 % for 94.5 %, < 20 % for 98.6 %;
  - only **2.5 % transposed**, 94.3 % of those by one semitone (key lock is on);
  - transition lengths peak at **multiples of 32 beats** (one dance-music phrase): 32, 64, 96 …;
  - cue points of the same track agree across DJs: 23.6 % identical, 40.4 % within one bar,
    73.6 % within 8 bars, 86.2 % within 16 bars: **cue choice follows shared rules** (structure).
- **Kim, Yang, Nam, DAFx 2022** (5,040 mixes, 50,742 transitions; convex fader + 3-band EQ
  estimation): EQ modelled as a DJ mixer's low shelf **180 Hz**, mid peak **1 kHz (Q 3)**, high shelf
  **3 kHz**; monotone gains (outgoing only falls, incoming only rises); a constant-power crossfade
  reconstructs real mixes worst, because "real-world DJ mixes have relatively **constant energy
  through transitions**" while fades dip in the middle.
- **DJtransGAN (Chen et al., ICASSP 2022):** differentiable fader + per-band fade curves (time and
  frequency axes), GAN trained on real mixes. Listening test: 136 valid of 188 participants
  (consistency filters); listeners first **mark when they notice the transition** (answers outside
  the transition region discarded), then rate Preference (1–5), Smoothness (1–5) and Melodious (1–3,
  "conflicting sounds"). Human best; GAN ≈ linear ≈ rule-based (rules by vocal presence:
  V→V, NV→V, V→NV, NV→NV, each a fade pattern + EQ preset, 4-band EQ). Experienced listeners blamed
  **pair choice and cue points**, and rated techniques they recognised higher.

### 2.4 Open implementations and patents

- **pear-desktop "AutoMix [Beta]" plugin (YouTube Music desktop, PR #4749, 2026):** analyses tempo,
  beat grid and downbeats **separately for the first and last ~45 s** (tempo drifts within songs);
  finds where a steady beat begins (normalised autocorrelation over 8-beat windows); Camelot keys
  that never block, only shorten (blend capped at 8 beats on a clash). Styles: **Beat Match**
  (blend), **Beat Cut** (sample-accurate cut on the downbeat, optional echo), **Segue** (wait until
  the ending decays ~16 dB under the body, ≤ 8 s, or one beat after a cold ending), **Smooth**
  (filtered fade). Auto beat-matches only when both beats are clearly steady (confidence ≥ 0.45,
  edge tempo drift ≤ 4 %, incoming beat within 3 s). Blend = the longest of 8/16/32 beats that fits
  ~20 s, starting on a bar, preferring a 4-bar phrase boundary. The incoming track is stretched
  (Signalsmith, ±5 %; both meet halfway beyond) and glides back to its tempo after the mix. EQ:
  isolator bands at 300 Hz / 3 kHz, kills to −48 dB; filter LP 120 Hz–16 kHz / HP 20 Hz–9 kHz;
  steps smoothed (1.2 s volume, 0.6 s EQ). **Bass: a hard swap on a bar only where both basses
  hit, a crossfade otherwise; "loop swaps repeat the last clean bar of beat under the next song".**
  Presets follow Spotify Mix's 22.
- **Apple, iOS 27 (July 2026):** AutoMix "will even remix the outro and intro of songs to perfectly
  align the tempo of the transitions. It will also **repeat parts of the outros and intros** to
  bridge the transition" (9to5Mac). Loop extension is mainstream now.
- **Patents:** Jehan, US 7842874 "Creating music by concatenative synthesis" (tempo interpolated
  over the transition, every segment stretched to keep beats aligned, tempos up to 40 % apart);
  Spotify US 10101960 family (mix-in/out points that keep equal power and drop low-energy parts),
  US 11461389 (transition points from candidate similarity), US 11714594 / US 12775439 (a CNN
  places cue points).

### 2.5 Commercial systems

- **Apple Music AutoMix (iOS 26, June 2025, on by default):** "time stretching and beat matching",
  transition at the "perfect moment" from key and tempo; sometimes only trims silence or does a
  plain crossfade; albums and some genres play without transitions. Complaints: eats endings and
  intros (skips 30–40 s of an intro to find a beat match), confused by false endings and complex
  meters. No EQ/effects reported. (Earlier note `2026-10-08-automix-transition-quality-research.md` §1.)
- **Spotify Mix (beta Aug 2025, own playlists):** AI-generated transitions you can edit; key/BPM shown;
  downbeats marked. Presets: **Fade** (crossfade + centre bass swap), **Rise** (overlap, bass swap at
  the end, low-pass in, high-pass out), **Blend** (smooth 3-band EQ fade), **Wave** (centre bass swap,
  low-pass in and out), **Melt** (fade + centre bass swap + high-pass), **Slam** (hard volume swap
  at the centre), Auto. EQ: centre bass (default), end bass swap, 3-band fade, none; 8 effects.
  Reported faults: failed beat matching at similar tempos, an incoming track that starts off-tempo
  and ramps, bass entering ~¼ note late.
- **djay (Algoriddim) Automix AI + Neural Mix:** finds "the best intro and outro sections", fade
  durations, EQ and filter moves; Neural Mix transitions "independently crossfade pairs of musical
  components of two songs so that a constant pace and energy is maintained throughout a transition
  without vocals or harmonies clashing"; named transitions Dissolve, Riser, Echo; "adding a reverb to
  wash out vocals". Real-time stems (AudioShake since djay 5). **Stems are disabled on Apple Music,
  Spotify and TIDAL tracks because of the streaming services' licence terms** (a constraint to put to
  the owner for AutoMix2's TIDAL side; see §6).
- **Mixxx Auto DJ (GPL, open source):** "Full Intro + Outro" (default, "most likely to sound good
  with the widest variety of tracks"): the crossfade is the shorter of the outro and the intro, and
  both play in full; "Fade At Outro Start" (aligns intro and outro starts, cuts a longer outro);
  "Full Track" / "Skip Silence" (fixed seconds; −60 dBFS). The analyser places only the intro start
  (first sound) and the outro end (last sound); intro end / outro start are set by hand. No
  beat matching, no loudness or spectral awareness.

## 3. Building blocks (pure Rust, checked 2026-12-12)

### 3.1 Beats and downbeats

- **Beat This! (Foscarin, Schlüter, Widmer, ISMIR 2024; CPJKU)**: beats + downbeats, no DBN needed.
  "The code and the published model weights are released under the MIT license" (some training
  data is copyrighted; weights are MIT). Checkpoints: `final` ~78 MB, `small` ~8 MB.
- **`beat-this` crate (v1.1.0, 2026-10-02, MIT; versions since 2026-03)**: a Rust port. 22,050 Hz mono
  → 128-band log-mel (an ONNX front end, ~270 KB) → the beat model over 30 s chunks → peak picking +
  downbeat snapping. Default backend **`rten`, pure Rust** (optional `ort` needs ONNX Runtime: not
  for us). Small model ~10 MB committed in its repo; full FP32 ~83 MB from its releases. M4 CPU: 4:32
  of audio in 4.6 s (rten), 9 s clip in 0.7 s; streaming API with bounded memory. Deps: `rten`,
  `rten-tensor`, `rubato` (already ours). **This replaces the DSP tracker for AutoMix2.**
- Mosaikbox's lesson stands: fit a grid (or warp beat by beat) for long overlaps; a BPM is not enough.

### 3.2 Song structure

- **All-In-One (Kim & Nam, WASPAA 2023; MIT code, weights licence unstated)**: beats, downbeats,
  10 labels (start, end, intro, outro, break, bridge, inst, solo, verse, chorus), but it runs on
  **Demucs stems** and NATTEN: not for the app; usable offline as a reference.
- **SongFormer (ASLP-lab, Oct 2025)**: better (SongFormBench ACC 0.807 vs 0.740), 2–4 s per song
  on a GPU, large self-supervised front end: offline reference only.
- **For the app:** novelty and repetition over **bar-synchronous features** (chroma, MFCC,
  loudness, onset density, low-band energy, vocal activity), boundaries snapped to downbeats
  (Mosaikbox, Bittner), phrase grid from downbeats in 4/8/16 bars; edge functions (intro-like /
  outro-like: sparse, low energy, no vocals, rhythm-only) from the same features.

### 3.3 Vocals and stems

- Vocal activity matters (Bittner 6.5 % mid-vocal failures; DJustify's main repair; Mosaikbox's clash
  rule). Options: (a) **HTDemucs** (vocal stem energy, and stems for stem-wise mixing): pure-Rust ports
  exist, `nikhilunni/demucs-rs` (Burn + wgpu, Apache-2.0) and `eclipse005/demucs-wgpu`
  (hand-written CPU + wgpu, MIT; "performance still being optimised"); 84 MB weights under
  Meta's Demucs terms; no CPU timings published. Heavy for an always-on player. (b) A **small
  singing-voice CNN** (Schlüter-style, ~1.4M params; MIT-licensed `keums/SingingVoiceDetection`
  exists but on Keras 2.1/TF 1.4; `elemusic-voicedetect-v1` wants a separated vocal stem and its
  licence is unclear): we could train our own on CC data (the Jamendo singing-voice corpus) with
  HTDemucs as an offline teacher, export ONNX, run it on `rten`. (c) DSP heuristics: unreliable on
  distorted guitars.
- **Licence note for the owner:** djay disables stem separation on TIDAL / Spotify / Apple Music
  tracks because of the services' licence terms. OxiTide is an unofficial personal client; whether
  stems may touch TIDAL audio is the owner's call (§6). Stems stay an optional later phase either way.

### 3.4 Time stretching (no C/C++)

- Pure-Rust options: `timestretch` (robmorgan, MIT, v0.4, varispeed + two-band keylock, EDM-oriented);
  ports of **Signalsmith Stretch** (MIT, ~1,060-line C++ header): `ioma8/signalsmith-stretch-rs`
  (no unsafe, f32, microfft, MSRV 1.97, v1.3) and `neodsp/audio-stretch` (first commit 2026-12-02:
  too new to trust yet); or our own port on `rustfft` (others report ~1.2k lines).
- **Roberts & Paliwal (JASA 2020, 2021)**: published objective measures were poor predictors of
  subjective TSM quality; their learned measure (PEAQ features + 9 TSM-artefact features + FCNN)
  reaches r = 0.86 to mean opinion scores, and ranks the **identity phase-locking phase vocoder**
  best overall for music (Elastique best on solo instruments and voice).
- **How much retiming is acceptable (Ishizaki, Hoashi, Takishima, ISMIR 2009; 96 listeners,
  pitch-preserving stretch, tempo ramped 5 % per 3 s after 15 s):** discomfort set in on average at
  **×1.227 faster / ×0.852 slower**; 11–15 % noticed anything within ±10 %; listeners are **more
  sensitive to slowing down** (their discomfort function: 0.765·(f−1) for f > 1, 1/f − 1 for f < 1).
  Their "optimal tempo adjustment" splits the change between both songs.
- **Design consequence:** retime only the outgoing track, gliding toward the incoming tempo over a
  phrase while it is still playing alone (a few % over 15–30 s is far below those thresholds), so the
  incoming track always plays untouched at its own tempo and pitch, and stays bit-perfect once the
  overlap ends. Its tail is already fully buffered in the FIFO, so stretching it is offline work.
  Bittner's alternative (both tracks glide beat by beat) stays an option for wide pairs.

## 4. Measuring smoothness

No accepted objective measure of DJ transition quality exists. Every paper above validates with
listening tests, and none correlates a metric with ratings convincingly (DJustify says so outright;
a third-party reproduction of a stem-aware study withdrew its correlation claim at 10 pairs). So the
plan is a **scorecard of interpretable measures, each grounded in a published result, calibrated
against the owner's blind ratings** (§4.4), not one invented number.

### 4.1 A framework: what "smooth" is made of

- **Medina-Gray, "Analyzing Modular Smoothness in Video Game Music", MTO 25.3 (2019).** Smoothness
  at a seam between two pieces of music (sequential, and simultaneous layers) along **meter**
  (pulse organisation), **timbre**, **pitch** (pitch-class content; consonance for simultaneous
  layers), **volume**, and **abruptness**. Simultaneous layers read as one piece when they agree in
  meter, volume, often pitch and sometimes timbre. These five are the axes of our scorecard.

### 4.2 Published measures we can compute

| Axis | Measure | Evidence |
|---|---|---|
| Volume | Short-term loudness (ITU-R BS.1770 K-weighted, 400 ms / 3 s) through the transition vs the two body levels: dip depth, bump height, slope | Kim et al. DAFx 2022: real DJ mixes keep **constant energy**; owner verdicts on AutoMix ("too faint", "next starts too loud") |
| Pitch | **Sensory roughness** of the overlap: Plomp–Levelt / Hutchinson–Knopoff over the ~20 strongest partials per 1/16-note frame, the cross-track part (A's partials against B's) | Gebhardt, Davies, Seeber, Applied Sciences 2016: min-roughness mixes rated most pleasant (34 listeners, 900 combinations; max roughness worst; key matching via Traktor no better, and Traktor agreed with an expert on only 6/20 keys) |
| Meter | Beat-phase error between the decks across the overlap; flam index (onsets 10–60 ms apart); downbeat agreement; beat-tracker continuity on the rendered output | Bittner 2017: "beats do not align" was the main failure (15 %) |
| Timbre | Step size and jerk of an audio-embedding trajectory through the transition, relative to the songs' own steps | Williams et al., AES AI & the Musician 2024: smoothness = **mean jerk** of the UMAP-reduced OpenL3/CAE/MFCC trajectory (1 Hz), via `traja`; heuristic, not validated against ratings |
| Abruptness | Novelty peak of the rendered stream at the transition vs the songs' own section changes (Foote checkerboard on a self-similarity matrix) | Seamless = no larger a change than the music makes by itself |
| Vocals | Seconds of simultaneous vocal activity; a vocal phrase cut mid-way | Bittner 2017 (6.5 % "mid-vocals"), Mosaikbox (> 2 s overlap = clash), DJustify gates |
| Content | Seconds of A and B dropped (eaten outro/intro) | Apple AutoMix's main complaint; the owner's choice of "Adaptive DJ" accepts some |
| Energy | Energy hole / silent gap in the rendered stream | DJustify's gate |

### 4.3 Learned / information-theoretic cross-checks (offline, Python only)

- **Musical surprisal from audio** (Bjare, Cantisani, Lattner, Widmer, ICASSP 2025; and with
  autoregressive diffusion, ISMIR 2025; code github.com/SonyCSLParis/audioic): information content of
  an autoregressive model over Music2Latent latents (~11 Hz). IC rises with timbral variation and
  loudness, more weakly with dissonance, rhythmic complexity and onset density, and detects segment
  boundaries. **A transition whose IC spike is no larger than the songs' own section changes is
  "expected".** Heavy; a validation tool, not a tuning loop.
- **Listener-style detectability:** DJtransGAN asked listeners to mark when they noticed the
  transition. Our blind sessions do the same: a transition nobody can place is seamless.

### 4.4 Calibrating against the owner

One expert listener, so the design favours sensitivity and consistency over population statistics:
multi-stimulus trials (the same pair rendered by 2–4 systems, blind and shuffled, rated 0–100 for
smoothness, MUSHRA-style, ITU-R BS.1534), a "mark when you hear the change" tap on some trials
(DJtransGAN), and hidden repeats to measure the owner's own consistency. Fit the scorecard's weights
to the ratings as a pairwise logistic model on feature differences (Bradley–Terry with features:
P(x ≻ y) = σ(w·(f(x) − f(y)))), which needs only ~100–150 judgements for ~6–8 weights, and report
the rank correlation of the calibrated score on held-out trials. The calibrated score is then the
lab's tuning target and the engine's per-transition log line.

## 5. What this means for AutoMix2 (synthesis)

1. **Where beats how.** Cue points on downbeats at phrase/section boundaries (Bittner, Mosaikbox,
   DJustify, pear-desktop); the exit inside the outro or last section, the entry inside the intro;
   never across a vocal phrase or into a quiet hole.
2. **Beat-match only when it will be right.** Neural beats and downbeats (Beat This! via `beat-this`
   on `rten`), confidence-gated, warped beat by beat (live drummers drift). A wrong beat match is the
   worst failure (Bittner 15 %); when beats are unsure, use a transition that needs no beat match.
3. **Constant energy.** Loudness-matched entry and EQ hand-offs; no mid-transition dip or bump
   (DAFx 2022; the owner's "too faint" / "too loud" verdicts).
4. **One bass, one lead voice at a time.** Bass swap on a downbeat (or a crossfade when the basses
   do not both hit, pear-desktop); overlap placed where at most one side sings; mids of the outgoing
   track ducked before the incoming vocal.
5. **Harmony shortens, it does not forbid.** Predicted roughness of the overlap (Gebhardt) shortens
   or filters the harmonic overlap; it never vetoes a transition (key clash: 0 % of failures in Bittner).
6. **Pick the technique per pair from measured properties**, not genre labels: rhythmic steadiness,
   beat confidence, tempo ratio, vocal activity, ending and opening type, predicted roughness. The
   owner's library is mostly pop and rock (live drums, fade-outs, hard endings, mixed sample rates),
   so the non-beat-matched techniques (segue on the beat, cut on the downbeat, echo-out, filter
   hand-off, loudness-matched long fades) matter as much as the long beat-matched blend.
7. **Variety.** Do not repeat the same technique back to back when another scores about as well.
8. **The incoming song stays intact.** It plays at its own tempo and pitch; only the outgoing track
   is retimed (a gentle glide), and the intro is only skipped within the intensity setting's limits.
9. **Plan from stored maps, verify the render, fall back cleanly.** Analyse whole tracks ahead of
   time (Local: the library job; TIDAL: the downloaded cache file), plan candidates from those maps,
   score the rendered overlap with the scorecard before it plays, and fall back to AutoMix (v1) when
   the maps are missing or no candidate passes.
10. **Measure every transition the same way** in the lab and in the engine log, so field data and
    lab data tune the same score.

## 6. Items for the owner

- **Stems on TIDAL audio.** djay disables stem separation on TIDAL / Spotify / Apple Music tracks
  because of the services' licence terms. AutoMix2 is designed without stems; a later optional
  stem phase (vocal/drum-aware mixing) needs the owner's call on whether it may touch TIDAL audio.
- **Now playing during a long overlap.** The engine advances the queue when the overlap starts
  (AutoMix behaviour); with 15–30 s overlaps the UI shows the next track while the old one still
  leads. Moving the switch to the hand-over point is possible later.
- **Intensity default.** "Balanced" (cuts outros and long ambient intros, not song bodies) unless
  the owner prefers Subtle or Bold after listening.

## Sources

- Williams, Meehan, Lattner, Pauwels, Barthet, TIME 2025 — [LIPIcs PDF](https://drops.dagstuhl.de/storage/00lipics/lipics-vol355-time2025/LIPIcs.TIME.2025.20/LIPIcs.TIME.2025.20.pdf)
- Sowula & Knees, Mosaikbox, ISMIR 2024 — [Zenodo](https://zenodo.org/records/14877463), [code](https://github.com/robaerd/mosaikbox)
- DJustify, 2026 — [arXiv 2610.33434](https://arxiv.org/abs/2610.33434)
- MixWeaver, ISMIR 2026 — [accepted papers](https://ismir2026.ismir.net/accepted-papers), [first author](https://5pacedo9.github.io/)
- Bittner et al., ISMIR 2017 — [PDF](https://archives.ismir.net/ismir2017/paper/000086.pdf)
- Robinson & Brown, graph-cut crossfades — [arXiv 2301.13380](https://arxiv.org/abs/2301.13380)
- Kim et al., ISMIR 2020 — [arXiv 2008.10267](https://arxiv.org/abs/2008.10267)
- Kim, Yang, Nam, DAFx 2022 — [PDF](https://mac.kaist.ac.kr/pubs/KimYangNam-dafx2022.pdf)
- Chen et al., DJtransGAN, ICASSP 2022 — [arXiv 2110.06525](https://arxiv.org/abs/2110.06525)
- Apple AutoMix — [9to5Mac (iOS 26)](https://9to5mac.com/2025/06/16/automix-apple-music-ios-26/), [Mac Observer](https://www.macobserver.com/tips/automix-explained-ios-26/), [9to5Mac (iOS 27)](https://9to5mac.com/2026/07/16/ios-27-makes-one-of-my-favorite-apple-music-features-even-better/)
- Spotify Mix — [RouteNote](https://routenote.com/blog/spotify-mix-customizable-transitions/), [LETT Music](https://www.lettmusic.com/blog/how-to-arrange-spotify-playlists)
- djay Automix AI / Neural Mix — [Algoriddim press release](https://www.algoriddim.com/press_releases/362-algoriddim-reinvents-djing-with-world-s-first-real-time-vocal-and-instrumental-separation-on-new-djay-pro-ai), [DJ Mag](https://djmag.com/news/new-djay-ai-ios-adds-improved-ai-mixing), [Neural Mix compatibility](https://help.algoriddim.com/topic/using-djay/neuralmix-compatibility)
- Mixxx Auto DJ — [manual 2.4](https://manual.mixxx.org/2.4/en/chapters/djing_with_mixxx.html)
- pear-desktop AutoMix plugin — [PR #4749](https://github.com/pear-devs/pear-desktop/pull/4749)
- Patents — [US 10101960](https://patents.google.com/patent/US10101960B2/en), [Spotify AB on Justia](https://patents.justia.com/assignee/spotify-ab), [Jehan on Justia](https://patents.justia.com/inventor/tristan-jehan)
- Gebhardt, Davies, Seeber, Applied Sciences 2016 — [MDPI](https://www.mdpi.com/2076-3417/6/5/123)
- Williams et al., AES AI & the Musician 2024 — [PDF](http://comma.eecs.qmul.ac.uk/assets/pdf/DJ_Timbre_Tool_AES_Paper.pdf)
- Medina-Gray, MTO 25.3 (2019) — [article](https://www.mtosmt.org/issues/mto.19.25.3/mto.19.25.3.medina.gray.html)
- Bjare et al., musical surprisal — [ICASSP 2025](https://arxiv.org/abs/2501.07474), [ISMIR 2025](https://arxiv.org/abs/2508.05306), [code](https://github.com/SonyCSLParis/audioic)
- AudioMix (Smoothness Index) — [IEEE Xplore](https://ieeexplore.ieee.org/abstract/document/11539530/)
- Beat This! — [CPJKU/beat_this](https://github.com/CPJKU/beat_this); [`beat-this` crate](https://docs.rs/crate/beat-this/latest)
- All-In-One — [mir-aidj/all-in-one](https://github.com/mir-aidj/all-in-one); SongFormer — [arXiv 2510.02797](https://arxiv.org/abs/2510.02797)
- HTDemucs in Rust — [nikhilunni/demucs-rs](https://github.com/nikhilunni/demucs-rs), [eclipse005/demucs-wgpu](https://github.com/eclipse005/demucs-wgpu)
- Singing-voice detectors — [keums/SingingVoiceDetection](https://github.com/keums/SingingVoiceDetection), [elemusic-voicedetect-v1](https://huggingface.co/elemusic/elemusic-voicedetect-v1)
- Time stretching — [`timestretch`](https://lib.rs/crates/timestretch), [signalsmith-stretch-rs](https://github.com/ioma8/signalsmith-stretch-rs), [neodsp/audio-stretch](https://github.com/neodsp/audio-stretch); Roberts & Paliwal [dataset](https://arxiv.org/abs/2006.00848), [measure](https://arxiv.org/abs/2006.06153)
- Ishizaki, Hoashi, Takishima, ISMIR 2009 — [PDF](https://archives.ismir.net/ismir2009/paper/000043.pdf)
- Datasets — [MTG-Jamendo](https://mtg.github.io/mtg-jamendo-dataset/), [UnmixDB](https://zenodo.org/record/1422385)
