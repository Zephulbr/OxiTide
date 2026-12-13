# AutoMix2: blind sessions 1 and 1b, and live smoke (owner)

- **Status:** Open (owner). Nothing here has been run by a person yet.
- **Plan:** `plans/2026-12-12-automix2.md` (tasks C2 and E2); branch `research/automix2`.

## Blind session 1 (calibrates the score)

The session is built from the lab's renders of your own music (library and the TIDAL cache) and lives in
`lab-out/session-1/` in the worktree (gitignored, never uploaded): 19 pages (16 song pairs and 3 hidden repeats),
69 clips; each page holds a hard cut, your AutoMix settings and AutoMix2 at its three intensities (identical versions
merged). About 45–60 minutes; it saves as you go, so it can be split over several sittings.

1. In the worktree: `py -I scripts/automix2/rate_server.py lab-out/session-1`
2. Open `http://127.0.0.1:8765/` in your browser (it only listens on this PC).
3. Each page holds the same song change made several ways, under letters, in a random order. Play each version from
   its start; press **M** the moment you notice the music moving to the next song; rate it from *jarring* to
   *seamless*; say **how mixed** it sounded (*not mixed*: one song fades or cuts into the next; *partly mixed*; *mixed
   like a DJ*: both songs playing together, in time); tick any fault you heard. Some pages come back later on purpose.
4. When done (or after any sitting), stop the server with Ctrl+C. The analysis is
   `py -I scripts/automix2/analyze_ratings.py lab-out/session-1 --out lab-out/session-1/report.md --weights lab-out/session-1/weights.json`
   (or ask Claude to run it): per-system ratings, how consistent the repeats were, when the change was noticed, how
   mixed each version sounded, the faults, and the score's weights fitted to your ratings.

- [ ] Session 1 rated (pages: __ of 19)
- [ ] Report read; weights applied to the score (Claude)

## Blind session 1b (blends against fades and cuts)

Session 1 holds no beat-matched blend at all (on shuffled pairs AutoMix2 rarely finds one), so it cannot tell whether
you prefer real mixes. Session 1b (`lab-out/session-1b/`, 10 pages: 8 tempo-compatible song pairs and 2 hidden
repeats, 40 clips, about 21 minutes of audio) puts the same pair side by side as a beat-matched Phrase Blend, a long
fade, a cut on the one, AutoMix2's own choice (Balanced) and your AutoMix settings. Four of the eight blends lock
the drums within ~6–12 ms, four are typical at 16–29 ms. Same steps as session 1, with `lab-out/session-1b` in
place of `lab-out/session-1` (run one session's server at a time).

- [ ] Session 1b rated (pages: __ of 10)

## Live smoke (the app)

Setup:

- Beat model: `node scripts/automix2/fetch-models.mjs` downloads Beat This! (~95 MB, MIT) into `models/beat-this`,
  which a dev build finds by itself. An installed preview build looks in `%APPDATA%\OxiTide Preview\automix2-models\`
  (copy `mel_spectrogram.onnx` and `beat_this.onnx` or `beat_this_small.onnx` there).
- Run from the worktree: `npm --prefix ui run app:dev`.
- Settings → AutoMix: a crossfade length (any, e.g. 5 s; it is AutoMix's fallback), **AutoMix2 (experimental)** on,
  intensity Balanced. The status line under it says how many songs were mapped this session.

Mapping starts when a track plays (it and the next one), about 5–10 s a song; a TIDAL track maps once its file is in
the cache. A transition needs both maps a little before the end: start a track from the top (or seek to at least
two minutes before its end), not right at the end. Same-album neighbours stay gapless while that setting is on.

| | Check | Result |
|---|---|---|
| 1 | Local → Local (different albums, shuffle): let tracks end on their own; the "Last transition" readout says *AutoMix2: …* with cue points | |
| 2 | TIDAL → TIDAL, and TIDAL ↔ Local | |
| 3 | Each recipe you meet (phrase blend, cut on the one, echo out, filter hand-off, beat segue, long fade): keep / tune, and why | |
| 4 | Pause, seek and skip during an AutoMix2 transition behave as with AutoMix | |
| 5 | A sample-rate change (e.g. 44.1 → 96 kHz) in shared and in exclusive output | |
| 6 | AutoMix2 off: transitions are AutoMix's again | |
| 7 | CPU while a song maps (Task Manager, thread `oxitide-automix2-maps`): no dropouts | |
| 8 | Intensity Subtle and Bold on a few pairs | |

Notes:
