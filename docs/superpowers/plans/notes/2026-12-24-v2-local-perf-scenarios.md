# The Local source's perf scenarios (2026-12-24)

**Status:** scripted and run on Linux; **not run on Windows yet**, where the numbers that count for the 2.0 gate come
from. `run-corpus.ps1 -Local`, on a release build.

V2-D42 agreed these scenarios and budgets on 2026-10-17. They are S19 to S23, `S1-local`, `S2-local` and `S7-mixed`;
what each does, and how to run them, is in `docs/agents/perf.md`.

## What was checked, and how

- **The library is real audio.** GStreamer decoded one in 45 of the FLACs to exactly the audio their checksums name, and
  the MP3s to 5.02 s each. All 900 FLACs of the small library have a checksum of their own.
- **`run-scenario.ps1` ran as it is** in PowerShell 7 on Linux, with only the Windows calls replaced (the identity and
  port checks), for S19-1k and S20 with its preparation. It uses nothing newer than PowerShell 5.1.
- **`drive.mjs` ran as it is** against WebKitGTK, through a bridge from its protocol to WebKit's.
- **Not checked:** WebView2 with a profile folder of its own, and everything else only Windows has.

## Linux numbers

No gate evidence: another system and engine, one run each, the library in the file cache. The PC of
`2026-12-24-linux-frame-pacing.md`, an optimised build without LTO.

| | Measured | Limit |
|---|---|---|
| First tracks listed | 74 ms | 1,000 |
| First scan, 20,000 tracks | 5.3 s | 120 |
| Rescan, nothing changed | 0.35 s | 5 |
| First sound | 14 ms | 300 |
| Underruns over two transitions | 0 | 0 |
| Queue of 10,000, half Local | 220 ms | 250 |
| Sort, 20,000 rows | 32 ms | 150 |
| Album open | 66 to 110 ms | 500 |
| A keystroke in the filter | 56 to 81 ms | 50 |

The last three are from a debug build in the three modes (the page is the same) and one run on a virtual display.
`S1-local`, `S2-local` and the scrolling frames have no valid optimised run: the screen had locked.

## Found on the way

- **The filter's keystroke is over its limit in WebKitGTK.** The slow one is the keystroke that replaces every row on
  screen. Finding the matches among 20,000 tracks takes 2 ms, so the time goes into drawing the rows. S6 has the same
  limit with 10,000 rows and reads 28 to 37 ms on Windows.
- **The first filter or sort waited for the whole list:** 4.9 s for 20,000 tracks. Fixed the same day; see below. No
  budget covers it. The scenarios record it as `list_load_ms`.

## The wait for the whole list

Tracks and an artist's page filter and sort in the page, so the first filter or sort loads every row. That took 100
calls of 200 rows, and each call counted and sorted the whole library again and then asked for every row by itself.

- **A page's rows are read together** (`summaries_at`, `index/read.rs`): two queries for a page instead of two for each
  row. Reading 20,000 tracks 200 at a time went from 2.1 s to 0.9.
- **The rest of the list comes 2,000 rows at a time** (`LIBRARY_BULK`): 0.17 s in the library. A list still opens with
  200, and the phone's pages stay at 200 or fewer. The other lists keep 200: 2,000 albums gain little (0.33 s to 0.25),
  a folder's cost is in its rows, a playlist asks TIDAL about each page's tracks, and artists were not measured.

S23-instrument, three runs each, the same PC and an optimised build without LTO, on a virtual display:

| | Before | After |
|---|---|---|
| `list_load_ms` | 4,897 to 4,910 | 816 to 846 |
| Peak memory, the page | 409 to 420 MB | 411 to 464 MB |
| Peak memory, the app | 292 to 294 MB | 297 to 298 MB |
| `filter_max_ms` | 57 to 58 | 59 |

Not tried: sorting and filtering in the library itself, M4's follow-up. It would move the sort's rules and the typo help
into SQL, too much for this close to the release.
