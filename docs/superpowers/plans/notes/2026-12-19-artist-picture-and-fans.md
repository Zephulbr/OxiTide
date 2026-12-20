# Artist pictures missing, fan count lower than TIDAL's

**Status:** Picture fixed on `fix/artist-picture-size` (off `release/1.x` after v1.2.1), UI gates
green locally, 2026-12-19; owner check in the app open. Fan count: not a bug; the owner chose
(2026-12-20) to show fans and listeners in 2.0 (`v2/artist-listeners`); 1.x keeps the follower
count.

Reported by the owner on 2026-12-19 with the artist "Overrated" (id `13886067`): no picture in
the hero where TIDAL's apps show one, and "346 fans" where TIDAL shows 877.

## Picture

OxiTide had the right picture (`c51ea121-e04a-4d36-b9b5-dd969f71cd3c`); the hero asked for a size
the CDN doesn't have for it. The hero still got its brown tint, because the palette reads the
160 px file.

`resources.tidal.com` keeps artist pictures in two families (HEAD requests, 2026-12-19, 7 older
and 4 newer images):

| Family | 80 | 160 | 320 | 480 | 640 | 750 | 1080 | 1280 |
|---|---|---|---|---|---|---|---|---|
| Older pictures | 403 | ✓ | ✓ | ✓ | 403 | ✓ | 403 | 403 |
| Newer uploads (and album covers) | ✓ | ✓ | ✓ | 403 | ✓ | ✓ | ✓ | ✓ |

The 2026-10-03 artist-page spike only met the older family, so `ARTIST_PICTURE_SIZE` was 480.
Now artist pictures are asked for only at 160, 320 or 750 (`lib/artwork.ts`
`artistPictureSize`): 750 for the hero (app and phone remote), the drawn size rounded up for the
stats rows, 320 for the remote's artist tiles.

Gates: `npm --prefix ui run check` 803 files, 0 errors; vitest 198 files / 1646 tests green.

Owner check: open Overrated (or any artist whose hero showed only the note icon); the picture
shows. An artist with an older picture (most big artists) still shows one.

## Fan count

A read-only probe with the owner's login (approved, deleted after) and TIDAL's web player code
(2026-12-15 build) agree:

- OpenAPI `artists/{id}` `numberOfFollowers` = 346. This is what OxiTide shows.
- TIDAL's apps read the page header of internal `v2/artist/{id}` (`countryCode`, `locale`,
  `deviceType=BROWSER`, `platform=WEB`). It only answers with an `x-tidal-client-version`
  header (the web player's version, e.g. `2026.12.15`); without it, 400 subStatus 1002. The
  header has `followersAmount` 346, `followingsAmount` 0 and `listeners` 877.
- The web player's artist header labels **`listeners`** as "N fans" whenever it is above 0, and
  falls back to `followersAmount` only when there are no listeners. So TIDAL's "877 fans" is a
  listener count; the follower count is the same 346 in both apps.
- OpenAPI `artists/{id}/relationships/followers` lists only 150 people (8 pages, back to
  2024-01-26), so it can't be counted for either number.

OxiTide's number is right as a follower count. To match TIDAL it would have to read the
internal v2 page (one more request per artist page, and a client-version header that TIDAL may
start checking), and show listeners. Options for the owner: keep followers as they are (maybe
relabel "fans" to "followers"); show TIDAL's number; or show both ("346 followers · 877
listeners").

Decision (2026-12-20): both, stacked beside the artist's name ("346 fans" over "877 listeners",
the numbers in the accent colour). It is a feature, so it goes to 2.0 only
(`plans/notes/2026-12-20-artist-listeners.md` on `release/2.x`); 1.x is unchanged.
