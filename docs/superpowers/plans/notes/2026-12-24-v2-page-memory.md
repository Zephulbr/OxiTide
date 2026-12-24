# Why 2.0's pages were heavier than 1.x's

**Status:** two causes found and fixed (2026-12-24, #98; the slow S3-hit in #99). The quick look on the
fix keeps every memory and frame limit (last section).

The quick look `corpus-20261224-003503` had 2.0 at 80 to 180 MB over 1.x (`corpus-20261111-043215`) on Tracks and in
Rack: S13 failed once on memory (882 MB, limit 865), S5-instrument once on `frame_p99_ms` (34.8, limit 33). The two
corpora of 2026-12-20 read the same, so it was not the new harness.

## How it was found

- **Same app, another page.** `vite preview` serves any commit's production UI on port 1420, and the debug exe loads it,
  so only the page differs (the method of `2026-11-04-v1-perf-regressions-webview.md`). The 1.2.1 page still runs on
  2.0's backend. A short S13 (Rack, one track playing, Tracks, twelve scrolls) takes 25 s and tells them apart: the
  page's process ends at 268 to 315 MB with 1.x's page and at 318 to 355 with 2.0's.
- **Where the memory is.** Light memory-infra dumps along the run: the browser's object heap (`blink_gc`) and the
  JS heap, and most of both is garbage that has not been collected yet. (Detailed dumps force a collection first and
  hide this.)
- Injected `<style>` elements do nothing in the app, because the CSP refuses them. A trial needs
  `document.adoptedStyleSheets`, and a look at a computed style to see that it took.

## 1. A proxy for every loaded track

The track pager (`lib/pager.svelte.ts`) kept its list in a deep `$state`. Svelte wraps an object in a proxy (eight
closures, a map and a signal per property) the first time something reads it. In 1.x only the rows on screen were read.
2.0's shared rows (`trackRows`, V2-D41) read every loaded track, its album and its artists: 14,030 proxies on the
owner's Tracks page, against 7,180.

The proxies were 9 MB. They cost far more than that, because the browser collects later the more is alive, and what it
had not collected yet grew with them.

The list is `$state.raw` now and replaced whole by every change, like the Local lists' (`lib/libraryPager.svelte.ts`).
A loaded track never changes in place.

| | 1.x page | 2.0 before | 2.0 after |
|---|---|---|---|
| Live JS heap on Tracks, after a collection | 12.6 MB | 19.0 MB | 9.9 MB |
| Short S13, all processes | 738, 821 (cold) | 791 to 829 | 719, 727 |
| Short S13, the page's process | 268, 315 (cold) | 318 to 355 | 248, 252 |
| S6 (10,000 rows), all processes | 720 | 773 to 782 | 712 to 727 |
| S6 filter, worst | 34.8 ms | 41.7 to 42.1 | 28.0 to 37.6 |
| S6 sort, worst | 48.4 ms | 54.7 to 58.9 | 45.1 to 53.1 |

The totals are of the debug exe, so they compare with each other and not with a corpus.

The player's queue is a deep `$state` too. With 10,000 items (S14) it reads level with 1.x, since only what the queue
rail shows is read, so it stays. So do the lists of the album, artist, radio and mix pages: a hundred rows at most.

## 2. Hidden hearts that faded with every colour step

A new cover's colours glide in over 36 steps, and each step restyles the whole page (`tokens.css`; stepped since
2026-11-04). On the favorites list every row holds a heart in the accent, invisible until the row is hovered, with a
120 ms colour fade of its own. So every step started 40 new fades, 4,200 to 5,900 per song change, and they had the
page restyled on every display frame in between.

Hidden row buttons now fade their opacity only; the colour fade comes with the hover or focus that shows them.

| Main-thread work per step on Tracks | 1.x page | 2.0 before | 2.0 after |
|---|---|---|---|
| Studio | 19.8 to 20.5 ms | 21.8 to 22.1 | 16.6 to 17.7 |
| Atmosphere | 19.7 to 19.8 ms | 22.1 to 22.6 | |

These steps are S5's slowest frames, so S5's `frame_p99_ms` follows them.

What is left of a step is the restyle itself, about 5 µs an element for 2,300 elements. Fewer steps (24 instead of 36)
would take a third off the total, and is the owner's call: it was offered on 2026-11-04 and 36 was chosen.

## Not the cause

- **CatJam:** no difference with it off.
- **The colour glide as such:** without it the short S13 ends about 45 MB lower, but 1.x has the same glide.
- **The quality readout** in the rows (four more elements each): no measurable cost per step.

## The quick look on the fix

`corpus-20261224-025114` (release build of `bd4a6ab8`, at volume 0; `check.mjs` exit 1, no gate evidence). Worst run:

| | 1.x, November | 2.0 before | 2.0 now | Limit |
|---|---|---|---|---|
| S13 memory | 749 MB | 882 | 784 | 865 |
| S5-instrument memory | 642 MB | 743 | 665 | 750 |
| S5-instrument `frame_p99_ms` | 20.8 | 34.8 | 27.8 | 33 |
| S5-atmosphere memory | 640 MB | 719 | 654 | 745 |
| S6 memory | 658 MB | 765 | 688 | 805 |
| S6 filter | 37 ms | 44.8 | 32.6 | 50 |
| S4 memory | 730 MB | 792 | 764 | 855 |
| S11 memory | 594 MB | 714 | 661 | 718 |

2.0 is still 15 to 70 MB over 1.x here, about 15 of it the app's own process. Two rows failed on the first try and held
on the second, and neither is the page:

- **S13 `cpu_app_pct` 2.0 (limit 1.9): the harness.** Every S13 that has to fetch its track reads 2.0, 1.x's first run of
  November too, and every one that finds it in the cache 1.6 to 1.7. The corpus takes the median of three runs; the quick
  look runs S13 once, right after S3-miss empties the cache, so it always failed. S13 now waits until its track is stored
  before it measures: 1.7 from an empty cache (memory 809 MB, everything within its limits).
- **S3-hit `ttfs_ms` 515 (limit 300): the wait for TIDAL's answer.** A play asks TIDAL for the track before it looks in
  the cache (`resolve_start` to `decode_start`). That took about 415 ms instead of the usual 160 when the track was
  played again as soon as it was stored: 465, 494, 413 and 240 ms to the first sound in four more tries from an empty
  cache. A stored track of an earlier start takes 190 to 210. The rows of November's 1.x corpus hold the same wait
  (423 ms, for the next track, which no budget reads). It could fail the full corpus, whose first S3-hit run starts from
  an empty cache; the next section is what came of it.

## A stored track no longer waits for TIDAL

The wait is TIDAL's own. With the HTTP client's connection log on, the slow request goes out within 1 ms on an open
connection that is reused, and the answer comes 416 ms later, against 158 to 165 for the others. It is not a retry (none
is logged) and not a new connection (TIDAL's edge is 8 ms away). So the track to play now starts from its stored copy
at once and TIDAL is asked alongside (`play_stored`, `docs/agents/audio.md`). Release builds, to the first sound:

| | Before | Now |
|---|---|---|
| A stored track, nothing playing | 186 to 203 ms | 28 to 30 ms |
| The same track again, as soon as it is stored | 465, 494, 413, 240 ms | 120, 157, 93, 161 ms |
| A stored track again while it plays | 189 to 208 ms | 140 to 155 ms |

What is left while something plays is the old audio in the device ring, which plays out first; the new track follows it
without a gap. Memory is level (644 to 652 MB before, 644 to 648 now, on the same page).
