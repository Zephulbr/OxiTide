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
- **The first filter or sort waits for the whole list:** 4.7 s for 20,000 tracks, in 100 calls of 200 rows. No budget
  covers it. M4 noted a sort in the library itself as a follow-up. The scenarios record it as `list_load_ms`.
