# Why 2.0's pages were heavier than 1.x's

**Status:** two causes found and fixed on `v2/lighter-tracks` (2026-12-24). The quick look on the fix is not run yet.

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
