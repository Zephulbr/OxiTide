# 2.0: artist picture sizes (the #71 fix, and what only 2.x needed)

**Status:** Built on `v2/artist-picture-size` off `release/2.x` (c5b25744), 2026-12-20; gates
below; owner check in the app open.

The 1.x fix (#71, `fix(artwork): ask for artist pictures at a size every picture has`, on
`release/1.x` after the v1.2.1 tag) would normally reach 2.0 by the forward merge. That merge
waits for v1.2.1's publish and tier C check (it also brings the going-back gate), so the owner
chose (2026-12-20) to fix 2.x now in its own PR. Background, the CDN size table and the probe:
`2026-12-19-artist-picture-and-fans.md` (comes with the forward merge).

## What changes

- **Same helper as 1.x.** `lib/artwork.ts` gains 750 in `CoverSize`, `ARTIST_PICTURE_SIZE` goes
  from 480 to 750, and `artistPictureSize(shown)` rounds a drawn size up to 160, 320 or 750
  (the only sizes both CDN families have). History stats rows use it; the phone remote's tiles
  ask for the default 320. The helper, the constant and their comments match 1.x line for line.
- **Artists index faces (2.x only).** `ArtistPortrait` asked for the picture at the drawn size,
  80 px in the index rows, which older pictures (most big artists) don't have, so `Cover` falls
  back to the music note there (read from the CDN table and the code; not seen in the app). The picture now goes through `artistPictureSize` (80 asks for 160).
  A collage's album covers keep half the size; covers have every size.
- **Local covers get a 750 step (2.x only).** A Local artist's picture is either a TIDAL photo
  looked up for them (V2-D44, a `tidal:` ref) or one of their own covers (a `local:` ref). The
  hero asks for `ARTIST_PICTURE_SIZE` either way, and `oxiart` and the phone's `/api/art` answer
  400 to a size outside `local_art::SIZES`, so 750 is added there (`[80, 160, 320, 480, 640,
  750, 1280]`, still the UI's `CoverSize` steps). A 750 thumbnail is rendered the first time one
  is asked for, like the other steps.
- Docs: `docs/agents/app-shell.md` (phone cover sizes) and the V2 spec's V2-D44 line ("artist
  pictures load at 480") follow.

## When `release/1.x` is merged forward

`ui/src/lib/artwork.ts`, `artwork.test.ts`, `HistoryStats.svelte` and `remote/convert.ts` will
conflict or merge to the same thing. Keep the 2.x side in each: it has the helper already, plus
the `local:` refs, the 750 step in the local test and the phone's `artRefFromLegacy`. The 1.x
note `2026-12-19-artist-picture-and-fans.md` comes over unchanged.

## Gates

All green locally, 2026-12-20: `cargo fmt --all -- --check`; `cargo clippy --workspace
--all-targets -- -D warnings`; `cargo test -p oxitide-app` (1269; the only Rust change is
`local_art::SIZES`); `npm --prefix ui run check` (1026 files, 0 errors, 0 warnings);
`npm --prefix ui test` (293 files, 2863 tests).

New tests: `ArtistPortrait.test.ts` (an 80px row asks for 160, the panel for 320, a collage's
covers stay at 80); `artwork.test.ts` reads `local_art.rs` and checks `SIZES` is every
`CoverSize` (a size added on one side only fails); the phone's Local artist page asks for its
cover at `?s=750`.

## Owner check (dev app or Preview build)

- [ ] TIDAL: Overrated's artist page shows the picture. A big artist (older picture) still does.
- [ ] TIDAL's Artists page, Name A–Z: the small faces in the index rows show pictures, not
  music notes, for big artists too. The panel and Date added's grid still show theirs. Local's
  Artists page too.
- [ ] Local: an artist with no looked-up picture shows one of their covers in the hero (the
  new 750 step); one with a looked-up TIDAL picture (V2-D44 on) shows it.
- [ ] History stats: the artists' round pictures show.
- [ ] Phone remote: a TIDAL artist page and a Local artist page show their pictures.
