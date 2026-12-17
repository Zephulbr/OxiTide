# The sidebar's sources block (plan)

- **Date:** 2026-12-09
- **Status:** built on `v2/ui-polish` (from `release/2.x`) and checked in the dev app. The owner smoke
  is open (`notes/2026-12-09-sidebar-sources-smoke.md`). The second commit (2026-12-10, below)
  replaces the lamp with the marker slot and adds Track keys and the motion.
- **Spec:** `docs/superpowers/specs/2026-12-09-oxitide-sidebar-sources-design.md` (SB-D1–SB-D10).
  It amends V2-D11.

## Tasks (one commit)

- **Model:**
  - `lib/sidebarPages.ts`: each source kind's pages (TIDAL: Feed + My Collection; Local: five
    pages) and `routeSourceKey` (the source a route belongs to).
  - `lib/sidebarLayout.svelte.ts`: the store in localStorage `oxitide.sidebar-layout` (view,
    hidden sources, open source, each source's pages and line). It also holds the migration from
    `oxitide.collection-layout` and `reorderSubset`, which moves a source among the sidebar's
    sources inside the full `[sources]` order.
  - `lib/collectionLayout.svelte.ts` keeps My Collection's catalog and the old layout's reader.
- **Status:** `lib/sourceStatus.ts`, a source's lamp state, words and accessible name, by
  precedence.
- **Drag:**
  - `lib/sortGeometry.ts`: variable-height reorder geometry.
  - `lib/sortable.svelte.ts`: the pointer reorder the arrange lists share (threshold, Esc, settle,
    click swallow).
- **Components:**
  - `SourceLamp.svelte`: the marker.
  - `SourceNav.svelte`: Stacked, Switcher, and the rail with its flyouts.
  - `SidebarArrange.svelte`: Arrange sidebar.
  - `Sidebar.svelte`: the shared pages, then OxiTide playlists, then the rule with the arrange
    pencil, then the sources block. Home no longer hides with TIDAL. The source order is written
    optimistically, and a refusal is reported through `onError`.
- **App:** `App.svelte` passes `nowSource` (the current track's source) and `onError` (a toast).
- **Rack:** the library tray reads TIDAL's page order from the new store (`orderedLibraryKeys`
  takes any keys and skips Feed).
- **Appearance:** a new `navMotion` flag (Atmosphere, not reduced motion) gates the glide and the
  rise.
- **Text:** 14 new `nav.*` keys with notes. The six My Collection edit-mode keys and
  `nav.myCollection` are retired from every catalog. Machine drafts cover the 23 shipped
  languages.
- **Docs:** DESIGN.md (base §2.17, §2.7's source heading), the atmosphere, instrument and rack
  DESIGN.md files, and `docs/agents/ui.md`.
- **Tests:**
  - pure: `sidebarLayout`, `sidebarPages`, `sourceStatus`, `sortGeometry`, `collectionLayout`;
  - components: `Sidebar`, `SidebarSources`, `SidebarOxitide`, `SidebarTagHealth`.

## Second commit: markers, Track keys and motion (2026-12-10)

From the side chat's approved mocks (spec "Revised 2026-12-10"; SB-D1, SB-D5, SB-D6, Motion).
- **Status:** `sourceStatus` gives a `marker` (`none`, `playing`, `work`, `attention`, `error`):
  needs-user/failed, then the current track's source (paused too; the label says "Paused", a new
  `nav.source.paused` key with machine drafts), then work. A playing source keeps its work words.
- **Components:** `SourceMarker.svelte` replaces `SourceLamp.svelte` (the record, the work ring, the
  dots). `SourceNav.svelte` draws the Switcher and the rail as Track keys with a plate, and keeps
  the slot in Stacked and the flyout's head.
- **Tokens:** the `--surface-sunken` / `--surface-raised` pair (and shadows) in tokens, themes,
  modes (Studio Neutral/Black) and forced colours; `--marker-progress` registered.
- **Motion:** `lib/navMotion.ts` (the block glide with the held name, the ghosts, the new pages'
  fade, the plate slide, the page pill). `Sidebar.svelte` adds the `.ghosts` overlay, the pill glide
  and `overflow-anchor: none`. `dragDrop.springing` drives the dwell sweep.
- **Fix:** the sources rule no longer shrinks (from 17px to 1px) when TIDAL's tree overflows the
  sidebar, which moved the whole block by 16px whenever TIDAL opened or closed.
- **Tests:** `sourceStatus`, `navMotion`, and the record, paused and rail plate cases in `Sidebar`
  and `SidebarSources`.

## Third commit: one record, and the page enter (2026-12-16)

From the side chat's prototype `record-and-pages.html` (spec "Revised 2026-12-16"; SB-D6).
- **One record:** `Sidebar.svelte` works out `rowHoldsRecord` (the queue's playlist row is listed:
  an OxiTide playlist, or a TIDAL playlist with TIDAL open whose row the tree draws,
  `playlistSort.treeShowsPlaylist`) and then passes SourceNav and Arrange no `nowSource`. The
  rail always leaves it on the source. A playlist row holding the record names its state (new
  `nav.playlistWithStatus`, drafts from each language's `nav.sourceWithStatus`); the tree's track
  count moves to `common.trackCount`.
- **Page enter:** `--rise` goes from 10px to 3px. `page-in` uses it too, and `page-in` and
  `.arrive` run over `--dur-state` instead of `--dur-view`. The shelves, Now Playing (× 1.2) and
  the player bar (× 0.4) follow the token.
- **Tests:** `treeShowsPlaylist`, and five Sidebar cases (a listed row, a closed folder, an open
  folder, an OxiTide row, the rail).

## Fourth commit: OxiTide playlists' line and pins (2026-12-16)

From the side chat's prototype `own-playlists-pins.html` (SB-D11; amends SB-D7, SB-D8, SB-D9).
- **Store:** `sidebarLayout` gains `own: { split, more, pinned }` (`normalizeOwn`), the pure
  `arrangeOwn` (pins first, the line never above a pin) and `ownRestRows` (rows at rest, keeping
  the played-from and open playlists), and `setOwnSplit`, `setOwnMore`, `setPinned` and `movePin`
  (`reorderSubset`, so a pin the list lacks keeps its place). Reset puts the line back at five.
- **Sidebar:** the rows at rest, Show more with its count and the drag spring, pinned rows' `pin`
  icon, the row menu (`menuFor`), the rail's menu pinned first. The pencil moves to the rule
  above the playlists; the bar, Done's focus and Esc move from `SidebarArrange` to `Sidebar`.
- **Arrange:** `OwnArrange.svelte` (pin toggles, pinned rows and the line dragging within their
  ranges); `ArrangeLine.svelte` is the line row both lists share. `createSortable` takes an
  optional `range`, and `sortTarget` now reaches the last slot (a drag to the end stopped one row
  short, since `dragBounds` stops it level with the last row's middle).
- **Playlist page:** *Pin to top* / *Unpin* first in its "…" menu; deleting a playlist unpins it.
- **Text:** `nav.own.*` and `nav.arrange.ownHint` are new; `nav.arrange.resetLabel` now names the
  lines too. Machine drafts in every language.
- **Tests:** the store's normalisation, ordering and methods; `sortGeometry`'s end slot and range;
  Sidebar cases for the line and count, pins past the line, the row menu, the played-from and open
  rows kept listed, pins before the list loads, the rail's menu, the Show more spring, and
  Arrange (its bar, the line's keys and drag, pin toggles and pin order, Esc); the playlist page's
  pin item and unpin on delete.

## 2026-12-16 series (side chat items #6, #7, the TIDAL tree's line, #5, #3)

One commit each.
- **#6, sizes and to-dos (SB-D12):** `SourceNav` draws Tag health's count as a to-do (`.todo`: the
  warning dot, then the number at full strength), moves it onto Show more while Tag health is
  under the line (`nav.showMoreIssues`), and gives Tag health a right-click item to hide it
  (`issueMenu`). `sidebarLayout` stores `issueCount`; Local's Settings card has the matching
  switch. Tests: `SidebarTagHealth` (look, Show more, closed source, hiding, the flyout),
  `SourcesPanel` (the switch), `sidebarLayout` (normalising).
- **#7, the chevron:** Stacked's source head ends in a `.chev` (`chevron-right`, 14px), shown on
  hover and `:focus-visible`, rotated 90° while open (`.glide` transition). Test: in Stacked heads
  only.
- **TIDAL tree's line (SB-D11):** `sidebarLayout` gains `trees` (`normalizeTree`, `tree`,
  `setTreeSplit`, `setTreeMore`; Reset puts the line back at five) and the generic `lineRows`
  (`ownRestRows` now uses it). `playlistSort` gains `shownEntries` (the tree's filter and sort,
  shared with `PlaylistTree`) and `entryHolds`. `SourceNav.treeLine` cuts the root and passes
  the rows to `PlaylistTree`; Show more follows with a size count and the spring.
  `TreeLineArrange.svelte` arranges the line under TIDAL's pages. Tests: the helpers, and Sidebar
  cases (five shown and the count, a folder as one, the played-from playlist kept with the
  record, the holding folder kept with the record on TIDAL until it opens, the spring, Arrange
  and Reset).
- **#5, the top row (variant A, owner's pick):** back and forward move into `.top-actions`
  beside the wordmark (`.top-btn`, 26px), and the history row goes. Settings stays with the
  shared pages; the footer (variant B) was built and shown, then dropped. Test: the top row's
  buttons and their absence in the rail.
- **#3, one choice control and one tab row (DESIGN §2.18):** `Segmented` takes the Track look (a
  sunken track, a raised plate with a 16% accent wash, the owner's pick of three in the real
  app), two sizes, `value` null, and radio semantics with a roving tab stop; it replaces the
  hand-built copies in `HistoryStats`, `PlaylistPicker` and `SidebarArrange`. `slidePlate` now
  also scales from the old plate's size. `Tabs.svelte` replaces History's and ArtistAll's rows
  (ArtistAll's sliding underline, now transform only). `rack.css` hides the plate. Tests moved
  from `aria-pressed` buttons to radios; new ones for the roving stop, the arrows, the mixed
  state and `Tabs`.

## Checks

- `npm --prefix ui run check`
- `npm --prefix ui test`
- `node scripts/i18n/check.mjs`
- the dev app over WebView2's remote debugging port: Stacked, Switcher, the rail flyout and
  Arrange, in Atmosphere and Studio.
