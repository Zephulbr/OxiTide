# Audio-key fixtures

The committed inputs for `crates/oxitide-local/tests/audio_key.rs` (V2-D32).
The tests only read these files: ffmpeg is needed to **regenerate** them, never
to run the suite.

Regenerate with:

```
node scripts/fixtures/make-audio-fixtures.mjs
```

The script checks for ffmpeg and for every encoder it needs, then fails loudly
rather than writing a partial set.

## How they were made

ffmpeg 9.0.2-full_build-www.gyan.dev, with `flac`, `libmp3lame`, `aac`,
`alac`, `pcm_s16le`, `pcm_s16be` and `libvorbis`.

Every tone is 1 second of a mono sine at 8 kHz, with
`title` / `artist` (`OxiTide`) / `album` (`V2 audio key fixtures`) metadata, so
each file starts with a real tag block that a test can rewrite. `tone-a.*`
is 440 Hz and `tone-b.*` is 660 Hz: the two sounds give the "different audio,
different key" pair for each format.

| File | Format | Notes |
|---|---|---|
| `tone-a.flac`, `tone-b.flac` | FLAC | STREAMINFO MD5 `b49cc2dbd8378e6e40f96d649fc3fa22` / `52a803cd7cacf115dd11824f20f42c28` |
| `tone-a-no-md5.flac`, `tone-b-no-md5.flac` | FLAC | the same audio with the 16 STREAMINFO MD5 bytes zeroed |
| `tone-a.mp3`, `tone-b.mp3` | MP3 (libmp3lame, 64 kbit/s) | Xing/Info frame with a LAME header |
| `tone-a-aac.m4a`, `tone-b-aac.m4a` | MP4 / AAC-LC (48 kbit/s) | |
| `tone-a-alac.m4a`, `tone-b-alac.m4a` | MP4 / ALAC | |
| `tone-a.wav`, `tone-b.wav` | WAV / PCM s16le | |
| `tone-a.aiff`, `tone-b.aiff` | AIFF / PCM s16be | |
| `tone-a.ogg`, `tone-b.ogg` | Ogg Vorbis (`-q:a 0`) | |
| `truncated.wav` | WAV | `tone-a.wav` cut at 60% of its length, mid data chunk |

The command shape for every file is:

```
ffmpeg -f lavfi -i sine=frequency=<440|660>:duration=1:sample_rate=8000 \
  -ac 1 -metadata title=... -metadata artist=OxiTide -metadata album=... \
  <codec args> tone-<a|b>.<ext>
```

`tone-*-no-md5.flac` is a byte copy of its MD5-bearing twin with only bytes
`8 + 18 .. 8 + 34` (STREAMINFO's MD5 field) set to zero; the script verifies
the `fLaC` marker and the first block header before patching.

`truncated.wav` keeps the header, whose data chunk still declares the full
length, so the demuxer fails on the last packet instead of seeing a clean end
of stream. It is the input for the `meta:` fallback test.

Each file is a few KB (the whole set is under 200 KB); the generator enforces
40 KB per file and 400 KB in total. FLAC, MP3, MP4, WAV and AIFF regenerate
byte-for-byte; Ogg pages carry a random stream serial, so a regeneration
rewrites the two `.ogg` files even though their audio packets are unchanged.
