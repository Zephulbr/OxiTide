# The perf corpus in under 2 hours

**Status:** in `release/2.x` (#96). The first real quick look ran as planned on 2026-12-24 (24 min); S8 and `S9-fast`
have not run with the app yet (last section).

The owner asked whether the ~40-minute look ahead and the ~5-hour corpus can be shorter without losing what they show.
Everything below is read from the raw rows of the 2026-11 corpora (`.superpowers/perf/runs-archive-*`), mostly the
last full one, `corpus-20261111-043215` (4 h 52 min, 72 launches).

| | Before | Now (estimated) |
|---|---|---|
| Quick look (`-Quick`) | ~40 min, short scenarios only | ~25 min, and S13, S4 and S11 with it |
| Full corpus | 4 h 52 min | ~1 h 50 min |
| Full corpus when the fast soak fails | | ~3 h 50 min |

## What went

- **30 s of nothing after every launch (~36 min per corpus).** `drive.mjs` gave each CDP command a 30 s timer and never
  cleared it, so Node stayed up for 30 s after the app had gone. Every one of the 72 launches shows it: 31.5 s between
  the app's last row and the next start. A stand-in run took 38.1 s before and 8.4 s now. In its place the runner waits
  until the debugging port is free and then 5 s.
- **Repeats of the long scenarios.** They hardly differ from run to run. Over the raw corpora, each verdict of five runs
  against every choice of fewer:

  | Scenario | Runs | Same verdict as five |
  |---|---|---|
  | S12 (hidden, 10 min each) | 5 → 2 | 300 of 300; both real failures (ticks and beat clocks while hidden) in every run |
  | S11 (paused, 5 min each) | 5 → 2 | 144 of 150; the 6 are one run's start-up memory (738 against 718) |
  | S13 (Rack) | 5 → 3 | 396 of 400; the 4 are the tick-sampled CPU of before 2026-11-04 and one 105 ms task |
  | S4 (gapless) | 5 → 3 | 115 of 120; the 5 are gaps of 98–103 ms at the 100 ms limit |

  The windows stay as long as they were, since the budgets were set on them. The short scenarios keep five runs: there
  the worst run counts, and a run takes seconds.
- **S8 no longer plays its ten tracks out twice (25 min → ~3).** It clears the cache, leaves each track once it is
  stored, and then starts each from the cache. The same ten misses and ten hits; and the first pass now always stores,
  where in two of the six 2026-11 runs it found every track in the cache already.
- **The 2 h soak only when the fast one fails.** `S9-fast` makes S9's 160 track changes 15 s apart, in 40 min.

## Why the soak was not simply cut

- Cut to an hour, S9 would have passed the run that failed: `corpus-20261111-043215` read +38 MB at 60 min and +106 at
  120 (limit 50).
- What S9 has caught grows **with the track changes**, not with time: the colour glide, ~0.8 MB a change
  (`2026-11-04-v1-perf-regressions-webview.md`). At a change every 6 s it grew more per change, not less (40 changes:
  +150 MB). So the same number of changes, closer together, is at least as strict, and `S9-fast` has S9's limits. If it
  fails, the 2 h soak runs by itself and decides.
- Growth with time alone shows less in 40 min. The preview's field log covers it better than 2 h did: sessions of 13.5 h
  (794 min of music) went from 412 to 441 MB private, 9.7 h from 391 to 410. Other long ones ended higher (14.3 h: 403
  → 806, 35 h: 363 → 576, 6.1 h: 498 → 659), in steps of 60–270 MB within 5 minutes, mostly with artist and playlist
  pages opening or the window in use, and mostly given back later. No scenario covers that. The field log says where to
  look, and is no gate evidence.

## What it does better

- Each scenario is checked as it ends, and the log says so; before, a breach showed after the last one.
- A failure gets a second try at the end, in its own folder (`runs-again`, `check-again.txt`). The corpus's own result
  stays the first one. In November, telling S9's one-off from a real failure took another 2 h corpus by hand.
- A run whose driver failed, or that left no file, now fails its scenario. It used to drop out of the numbers.
- S16-local-off runs only when S16-local fails: it is there to say whether the analysis is the reason.

## Open

- [x] The first quick look with the app, `corpus-20261224-003503` (24 min with its second tries): the app was gone within
      0.1 s of the driver every time, no scenario had a warning line, and S5 and S11 read as they did under the old harness
      on 2026-12-20.
- [ ] The first `S9-fast`: 160 changes in its log, and its growth beside S9's of November (+23 to +106).
- [ ] The first S8: ten misses, then ten hits.
