# Analysis end-to-end fixtures

The lossy inputs of `crates/oxitide-app/src/analysis/e2e.rs` (V2 M6 T43). The tests only
read these files: ffmpeg is needed to **regenerate** them, never to run the suite.

```
node scripts/fixtures/make-analysis-fixtures.mjs
```

| File | Format | Audio |
|---|---|---|
| `a.mp3` | MP3, libmp3lame 48 kbit/s, 44.1 kHz mono | 5 s sine at 220 Hz, 0.35 gain, 0.2 s fade in, 1.5 s fade out |
| `b.mp3` | the same | the same at 330 Hz |

Each starts with a Xing/Info frame carrying the LAME-style extension (encoder delay and
padding). ffmpeg 9.1 (`9.1-full_build-www.gyan.dev`, the build that made these) names
the encoder `Lavc…` in it; older builds wrote `LAME…`. The gapless decoder trims the delay
and padding, which `the_mp3_fixtures_decode_to_their_source_length` checks (5 s exactly).

The FLAC (44.1 kHz) and 48 kHz files of the same test are written by the test itself
(`analysis/testing.rs`, `write_flac`: verbatim subframes, so no encoder is needed and
nothing large is committed).
