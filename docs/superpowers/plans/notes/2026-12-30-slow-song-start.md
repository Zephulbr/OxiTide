# Slow song start (issue #136)

- **Date:** 2026-12-30
- **Status:** **Parts 1, 2 and 4 done** on `fix/slow-song-change`; part 3 stays open until the reporter has tried a build with part 4.
- **Report:** songs sometimes take 5 to 10 s to start when changing songs, mostly right after launch or after a while without a change.

## What we know

The reporter answered on 2026-12-30: "Block AI-generated content" is on, and the player shows no message during the wait. That makes the filter the most likely cause (part 4), not yet confirmed by them:

- Before a play, the app looked up the AI label of every song in the list, 20 per request, one request after the other: 50 requests for 1,000 songs. The player was only told to start afterwards, so it had nothing to show.
- Past 2,000 known songs, saving the labels also dropped the older ones from memory, so a long list was looked up again on each play.
- A play also waited for any other lookup under way, such as the rest of a long playlist, even when its own songs were known. That fits "from search".

It does not fully explain "after a while without a change". Their diagnostics (1.2.3, from 16:55 to 22:12 UTC) have no warning about request limits or failed connections, which that version writes, so rate limiting is unlikely. A TIDAL address that never answers leaves no trace in 1.2.3 and is still possible (part 3). The one 403 in it is a stream link that expired during a long break; the app replaced it after one retry.

Another cause was ours too. A song change shared the connection with the old song's segment, which was downloaded to its end, and with the preload of the song after it.

## What changed

1. Leaving a song stops its downloads inside a segment, and the next song is preloaded only once the current one is heard.
2. A start that takes over 1 s shows "waiting for network…", and the log says what took the time. "Copy diagnostics" includes that line, without a track id.
3. **Open:** try TIDAL's other addresses sooner, and respect the wait it asks for when it limits requests. Decide with the reporter's `slow start` lines.
4. With the AI filter on, a play waits only for the label of the song it starts with, when it is unknown, and at most 1 s. The rest of the queue is checked while it plays, and blocked songs leave it. Two things follow from that: Shuffle picks its first song before the check, so a blocked one can be heard briefly before it is skipped, and rows can leave a long queue in the first seconds.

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
- [ ] With "Block AI-generated content" on, play from the middle of a long playlist not opened before, then another song in it: both start at once.
- [ ] The same with Shuffle, and with a song from search right after starting a long playlist.
- [ ] With a song labelled AI further down a list, play the list: it leaves the queue, and the playing song is not interrupted.
