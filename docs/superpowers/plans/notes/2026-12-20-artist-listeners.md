# Artist hero: fans and listeners

**Status:** Built on `v2/artist-listeners` (off `release/2.x` after PR #69), 2026-12-20; local
gates below; owner smoke open.

Follows the 2026-12-19 report on the artist "Overrated" (id `13886067`): OxiTide showed "346
fans", TIDAL's apps "877 fans". Both apps have 346 followers; TIDAL's header shows its
**listeners** (877) under the "fans" label whenever there are any. The investigation (a
read-only probe with the owner's login, deleted after, and TIDAL's web player code) is in
`2026-12-19-artist-picture-and-fans.md` on `release/1.x` (arrives here with the next forward
merge). Owner's choice, from an HTML mock: show both, as a stack beside the name, the numbers in
`--accent` (the same colour as Play).

## What changed

- `TidalClient::artist_profile` reads the listener count beside its OpenAPI call
  (`tokio::join!`): internal v2 `artist/{id}` (`countryCode`, `locale=en_US`,
  `deviceType=BROWSER`, `platform=WEB`), header `listeners`. That page answers 400 (subStatus
  1002) without `x-tidal-client-version`, so `artist/` joins `home/` in the client's
  version-header paths (`WEB_PAGE_PATHS`; the constant is now `WEB_CLIENT_VERSION`). The read is
  best-effort: any failure is logged ("artist listeners unavailable") and the profile loads
  without listeners. Followers stay the OpenAPI `numberOfFollowers`.
- `ArtistProfile.listeners` (`Option<u64>`, camelCase `listeners`), mirrored in `api.ts`. No new
  command: `get_artist_profile` carries it, the phone remote included (its page doesn't show
  counts).
- `ArtistHero`: "346 FANS" over "877 LISTENERS", the bottom line on the name's baseline, each
  number in `--accent`. Listeners are hidden at 0 or when absent; a Local artist keeps its stats
  line. The hard-coded English "fan/fans" moved to `t()` (`artist.fans`, `artist.listeners`,
  ICU plurals around a `{number}` slot split with `tSplit`), drafted as `machine` in all 23
  shipped languages.
- `ui/design/DESIGN.md` ("Artist hero counts") and `ui/design/atmosphere/DESIGN.md`.

## Gates (local, 2026-12-20, Windows, below-normal priority)

- `cargo fmt --all -- --check` clean; `cargo clippy --workspace --all-targets -- -D warnings`
  clean.
- `cargo test --workspace` green: oxitide-app 1269, oxitide-audio 559 + 5 ignored,
  oxitide-tidal 357 (3 new listener tests; the client-version test now covers `artist/`), the
  other crates and doc tests green.
- `npm --prefix ui run check` 1025 files, 0 errors / 0 warnings; vitest 292 files / 2856 tests
  green (5 new in `ArtistHero.test.ts`).
- `node scripts/i18n/check.mjs` 0 errors; none of its 231 warnings names the new keys.

## Owner smoke

- [ ] Overrated: "346 FANS" over "877 LISTENERS" beside the name, numbers in the Play colour;
      the bottom line level with the name's baseline.
- [ ] Play something with a different cover colour, reopen the artist: the numbers follow Play.
- [ ] A big artist (e.g. AC/DC): compact numbers ("1.1M FANS").
- [ ] A Local artist: its "N albums" line, unchanged.
- [ ] Narrow window (queue docked): the stack drops under the name and stays readable.
- [ ] Another language (Settings → Language, e.g. Deutsch): "346 FANS / 877 HÖRER".
