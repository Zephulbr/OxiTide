# TIDAL Rewind and listening history on Home

**Status:** Built on `feat/home-rewind` (from `release/1.x`), for v1.1.13; owner smoke open.
Then forward into `release/2.x` by hand (2.x's Home is the composed per-source Home, so the
merge conflicts in `Home.svelte`; the Rewind card goes in the free space beside Local's
"Fresh from your library" there, as the owner asked).

Owner request, 2026-12-03: TIDAL's Rewind 2026 shortcut (a link to its year-in-review site,
not a playlist) and its "Your listening history" row (the all-time, yearly and monthly
history mixes; the "2026" mix holds the year's Rewind songs) on OxiTide's Home.

## What TIDAL sends

Read from the owner's account with OxiTide's stored sign-in (2026-12-03), not the web player:
TIDAL's bot check blocks automated browsers.

- Both live in the **v2** home feed, `GET v2/home/feed/static?deviceType=BROWSER&platform=WEB&locale=en_US`
  (OxiTide's Home otherwise reads v1 `pages/home` and `pages/for_you`, which carry neither).
  The `home/…` endpoints answer 400 without `locale` (any language tag; mix titles come back
  in English regardless) and without an `x-tidal-client-version` header (any value).
- The feed is `{header, items: [modules], page}`. Modules: `SHORTCUT_LIST`,
  `HORIZONTAL_LIST` (`SUGGESTED_RADIOS_MIXES`, `DAILY_MIXES`, `HISTORY_MIXES`, …),
  `COMPACT_GRID_CARD`. Entries are `{type, data}`.
- **Rewind:** a `SHORTCUT_LIST` entry `{type: "DEEP_LINK", data: {title: "Rewind 2026",
  id: "rewind_url", url: "https://rewind.tidal.com/2026/<per-user uuid>?src=app&lang=en_US",
  externalUrl: true}}`. No artwork; TIDAL's tile shows the same cover as the yearly mix.
  Other deep links share the type (`tidal://my-collection/tracks`).
- **History:** the `HISTORY_MIXES` module (10 entries), `{type: "MIX", data: {type:
  HISTORY_ALLTIME_MIX | HISTORY_YEARLY_MIX | HISTORY_MONTHLY_MIX, id, mixDate ("alltime",
  "2026", "2026-11"), mixImages: [{size, url}], titleTextInfo.text, subtitleTextInfo.text}}`.
  View all: `v2/home/pages/HISTORY_MIXES/view-all` (`{title, itemLayout: "GRID", items}`; 48
  mixes back to 2023 on the owner's account). The ids open through v1 `pages/mix` like any
  mix (the existing Mix page).
- Covers: `images.tidal.com` and `resources.tidal.com`, and the 2026 yearly mix's on
  **`rewind.tidal.com`** (`/2026/rewind_cover_2026_533.jpg`).

## What changed

- `oxitide-tidal`: `home.rs` (`home_extras`, `history_mixes`; lenient `serde_json::Value`
  parsing, unknown modules and types skipped). The Rewind link is kept only on
  `https://rewind.tidal.com/`; its art is the yearly history mix whose `mixDate` matches the
  link's year. `client.rs` sends `x-tidal-client-version` on v2 `home/` GETs only.
- `oxitide-app`: `get_home_extras` and `get_history_mixes` (async), registered, and listed as
  `NOT_EXPOSED` to the phone remote. The opener capability allows `https://rewind.tidal.com/*`;
  both CSPs' `img-src` allow `https://rewind.tidal.com`.
- UI: `RewindCard.svelte` under Jump back in; "Your listening history" carousel between
  Recently played and Made for you (Made for you drops any mix the history row shows); View
  all is the `section` route with `source: "listeningHistory"`. Both join Home's reveal and
  hide when TIDAL sends nothing. Made for you's "See all" is now `t("artist.viewAll")`.
- Five new `app.json` messages, machine-drafted for the 23 shipped languages.

## Owner smoke

On a build of this branch, signed in:

- [ ] Home shows the Rewind 2026 card under Jump back in, with the Rewind cover. Click it:
      the browser opens your Rewind page.
- [ ] "Your listening history" sits between Recently played and Made for you: My Most
      Listened, 2026 (Rewind cover), then the months. None of them repeats in Made for you.
- [ ] Open "2026": the mix page loads its tracks and header cover; play it.
- [ ] View all: the page lists every history mix (back to your first year); open one.
- [ ] Switch the language (e.g. Deutsch): the card and row labels follow; mix names stay
      TIDAL's English.
- [ ] Narrow window (720px) and 150 % zoom: the card stays one tidy row.
