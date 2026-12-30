# Slow song start (issue #136)

- **Date:** 2026-12-30
- **Status:** **Parts 1 and 2 done** on `fix/slow-song-change`; part 3 waits for the reporter's answer.
- **Report:** songs sometimes take 5 to 10 s to start when changing songs, mostly right after launch or after a while without a change.

## What we know

The reporter's cause is not confirmed: the report has no log. What fits it best is a new connection to TIDAL that is slow to open. Rate limiting is possible. The length of the playlist is unlikely to matter, unless "Block AI-generated content" is on (it looks up every listed track before playing; read in the code, not timed).

One cause was ours. A song change shared the connection with the old song's segment, which was downloaded to its end, and with the preload of the song after it.

## What changed

1. Leaving a song stops its downloads inside a segment, and the next song is preloaded only once the current one is heard.
2. A start that takes over 1 s shows "waiting for network…", and the log says what took the time. "Copy diagnostics" includes that line, without a track id.
3. **Open:** try TIDAL's other addresses sooner, and respect the wait it asks for when it limits requests. Decide with the reporter's `slow start` lines.

## Measured

From the play command to the first audio, in ms. Local server with a throttled link, debug build, one run per cell, so differences of a few dozen ms mean nothing. "Alone" is a song with nothing else downloading.

| Song change | 100 Mbit/s | 50 | 20 | 10 |
|---|---|---|---|---|
| Lossless, before | 174 | 308 | 744 | 1455 |
| Lossless, after | 78 | 121 | 265 | 441 |
| Lossless, alone (after) | 52 | 91 | 196 | 374 |
| 24/192, before | 656 | 1098 | 3787 | 8250 |
| 24/192, after | 316 | 571 | 1225 | 2397 |
| 24/192, alone (after) | 271 | 534 | 1163 | 2293 |

With 1, 2 and 3 of the 4 API addresses silent, a start still takes 2.5, 5.0 and 7.5 s (part 3). It now shows as waiting and is logged as `resolve 2511 ms`, `5020 ms` and `7522 ms`.

Not measured: the app itself against TIDAL, and the perf harness (S3 and S4 cover starts and gapless advances).

## Smoke (owner)

- [ ] Change songs quickly several times: each starts, and the last one picked is the one that plays.
- [ ] Let one song run into the next, with crossfade or AutoMix off and on: no gap, and the transition sounds as before.
- [ ] With AutoMix on, seek to about 20 s before the end: the transition still happens.
- [ ] After a few song changes the log has one `track … started in … ms` line per song.
