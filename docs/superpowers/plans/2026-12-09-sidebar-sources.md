# The sidebar's sources block (plan)

- **Date:** 2026-12-09
- **Status:** built on `v2/ui-polish` (from `release/2.x`) and checked in the dev app. The owner smoke
  is open (`notes/2026-12-09-sidebar-sources-smoke.md`). The lamp's look and motion are still being
  discussed, so expect a follow-up commit to `SourceLamp.svelte`.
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

## Checks

- `npm --prefix ui run check`
- `npm --prefix ui test`
- `node scripts/i18n/check.mjs`
- the dev app over WebView2's remote debugging port: Stacked, Switcher, the rail flyout and
  Arrange, in Atmosphere and Studio.
