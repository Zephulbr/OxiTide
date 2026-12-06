# Local library: artist pictures and missing covers (preliminary research)

**Status:** decided 2026-12-05 (V2-D44): the owner chose step 2's TIDAL artist pictures and step 3's
Cover Art Archive covers, both opt-in, built on `feat/local-fetched-art`. The local sources (an
artist folder's `artist.jpg`, embedded artist pictures, a user-picked picture) and MBID-first
matching are still open. Owner asked 2026-12-04 whether OxiTide should fetch artist pictures and
covers for the Local library.

## Where 2.0 stands

- **Artist pictures:** a local file carries no artist photo, so every Local artist showed the
  placeholder note. Since 2026-12-04 an artist's picture is a cover of theirs (V2-D41 amendment,
  `index/read.rs` `artist_with_art`): the image on most of their tracks, albums they are the
  album artist of first. TIDAL does the same for an artist without a picture (`cover_fallback`).
- **Covers:** embedded front cover, else a folder image in a one-album folder (V2-D30, amended
  2026-12-04). On the owner's library 742 of 743 tracks have an embedded cover; 1 has none.
- **Scope:** the V2 spec lists "MusicBrainz lookup (auto-tag)" and "cross-source matching (ISRC)"
  as out of 2.0. Fetching pictures is the same kind of work, so it is a 2.x item.

## What else the owner's library showed

Not artwork, but the same data-quality family, worth a tag-health check later:

- `ALBUMARTIST` and `ALBUM ARTIST` both set made "Foreigner, Foreigner" a second artist. Fixed in
  the tag reader (`tags::READER_VERSION` 2; the next scan re-reads every file once).
- "Blue Öyster Cult" and "The Blue Öyster Cult" are two artists. A tag-health "similar artist
  names" check (leading "The", punctuation) could offer to merge them through the tag editor.

## Options

### Without the network

| Source | What it gives | Notes |
|---|---|---|
| Album cover (done) | a stand-in artist picture | Always there when any track has art. |
| `artist.jpg` / `folder.jpg` in an artist folder | a real photo | Kodi / Jellyfin / Plex convention for `Artist/Album/` layouts. Free to read during the scan, like the folder cover. Useless for a flat library like the owner's. |
| Embedded picture of type "Artist" / "Lead artist" (FLAC / ID3 picture types 7, 8) | a real photo | Rare in practice; cheap to read in the same tag parse. |
| A picture the user picks | a real photo | Per-artist override, stored in the app's data folder, served by hash like any Local image. Fits the tag editor's "pick a cover" flow. |

### From a service

| Service | Artist photos | Album covers | Key / terms | Fit |
|---|---|---|---|---|
| **TIDAL** (already signed in) | yes, the same pictures TIDAL pages show | yes | the owner's own account; no new origin (images come from the TIDAL CDN already in the CSP) | Best first step. A matched artist's picture is just an `ArtRef` `tidal:<uuid>`, which `coverUrl` already renders. |
| MusicBrainz + Cover Art Archive | no photos (only links to Wikidata) | yes, by release MBID | free, no key; 1 request/s, a descriptive User-Agent with a project contact (never the user's) | Good for covers, and the natural base for the 2.x "MusicBrainz lookup". MBIDs are often already in tags (`musicbrainz_artist_ids` is read). |
| Wikidata / Wikimedia Commons | yes (image property via the MB artist's Wikidata link) | no | free; each image has its own licence and attribution | Patchy coverage; attribution needs a UI place. |
| fanart.tv | yes (thumbs, backgrounds, logos by MBID) | some | API key required (project key), terms to read | Rich, but needs a key in a public repo. |
| TheAudioDB | yes | yes | API key; a limited free tier, paid for more | Same key problem. |
| Deezer public API | yes | yes | no key for search; terms not checked | Check the terms before considering it. |
| Last.fm | no (artist images were withdrawn in 2019) | yes | API key | Not useful for photos. |
| Discogs, Spotify | yes | yes | token / client credentials; terms limit image use | Not a fit. |

Facts in this table are from memory and must be re-checked (keys, limits, terms) before a plan.

## Matching

- **By MBID** when the tags have one: exact.
- **TIDAL by name** is ambiguous ("Kansas", "Warrant"). Confirm a candidate by overlap: the TIDAL
  artist must have an album whose normalised title matches one of the local artist's albums.
  No confirmation, no picture: a wrong photo is worse than a cover.
- **ISRC** (when tagged) pins a track on TIDAL exactly, and with it the album and artist. This
  is the "cross-source matching (ISRC)" item already on the 2.x list.

## Shape, if it is built

- **Opt-in**, per service, in Settings → Sources → Local ("Fetch artist pictures from TIDAL"),
  because it sends the library's artist and album names to that service. Off by default.
- **A background job** like the analysis job (V2-D28): never part of a scan, paced, resumable,
  paused while a drive is away; results in `local.db` (`artist_pictures`: artist id, source,
  art ref, matched-by, fetched-at, a "no match" row so it is not asked again every start).
- **Serving:** a TIDAL match stores `tidal:<uuid>` and needs nothing new. A fetched file from any
  other service is downloaded in Rust into the art cache and served through `oxiart` by hash, so
  the webview CSP gains no new origins.
- **Overrides win:** a user-picked picture, then a local `artist.jpg`, then a fetched one, then
  the album-cover stand-in.
- **Rebuild invariant (V2-D31):** fetched pictures are not derived from files, so they live beside
  the index rather than being recomputed by a rescan; forgetting a folder keeps them, rebuilding
  `local.db` loses only what can be fetched again.

## Suggested order

1. 2.0: the album-cover stand-in (done).
2. 2.1 candidate: TIDAL artist pictures, opt-in, name match confirmed by an album; plus the free
   local sources (`artist.jpg`, embedded artist pictures, a user-picked picture).
3. 2.x, with "MusicBrainz lookup": Cover Art Archive for albums without art, MBID-first matching.
