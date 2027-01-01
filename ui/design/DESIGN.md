# OxiTide design system

The build reference for OxiTide's UI. Each mode has its own design file because the modes
are deliberately different products on one engine; this file holds what they share.

| Mode | `data-mode` | Personality | Design file |
|---|---|---|---|
| Atmosphere (default) | `atmosphere` | A listening room at night; the record sleeve is the lamp. Glass over the artwork, motion answers the music. | [atmosphere/DESIGN.md](atmosphere/DESIGN.md) |
| Studio (formerly Instrument) | `instrument` | The mastering desk: Atmosphere with the dial at zero. Static, dense, nothing moves unless you touched it. Dark tones: Warm / Neutral / Black (`data-tone`). | [instrument/DESIGN.md](instrument/DESIGN.md) |
| Hi-Fi Rack | `rack` | A premium late-80s/90s component stack: black glass, amber VFDs, light-bar keys, real needles. | [rack/DESIGN.md](rack/DESIGN.md) |

Decision records live in `docs/superpowers/specs/` (dated); these files describe the
current system and must be updated in the same change that alters it.

---

## 1. The contract every mode keeps

1. **Three token layers.** Base (static) → dynamic seed (`--dyn-*`, driven by cover
   analysis) → **semantic** (`--bg`, `--text`, `--accent`, `--surface-*`, `--pane-*`, …).
   Components read semantic tokens only. Files: `ui/src/styles/tokens.css` (base +
   semantic + motion + flags), `modes.css` (per-mode overrides), `themes.css` (light
   inversion), `fonts.css`.
2. **Components never branch on mode or theme.** A component that needs `if mode` means
   the token or flag surface is incomplete — extend it. The single sanctioned exception
   is `App.svelte` choosing `RackShell` from `appearance.rackShell` (Rack spec RK-D1);
   Rack-only components under `ui/src/lib/rack/` may read Rack's private `--rack-*`
   tokens, which exist only under `[data-mode="rack"]`.
3. **Mode and theme are orthogonal attributes** on `<html>`: `data-mode`
   (`atmosphere | instrument | rack`) and `data-theme` (`dark | light`). Rack is always
   dark: `data-theme` is `dark` there whatever the setting (no light variant is planned). `data-tone`
   (`warm | neutral | black`) is always present but only Studio (`instrument`) in the
   dark theme reads it.
4. **Feature flags** live as CSS numbers (`--flag-*`) for presentation gates and as JS
   getters on the `appearance` singleton for behaviour (`discSpin`, `waveSeek`,
   `rackShell`, …).
5. **Each mode remembers its own text, layout and Dynamic colour settings**
   (`ModeLook` in `config.rs`, `[ui.looks.<mode>]`): switching modes stores the
   current look under the mode being left and restores the next one's; a mode's
   first visit keeps the look it arrives with. Everything else (theme, tone, cat,
   queue width) is per user. Typeface `auto` still has per-mode defaults; Rack
   replaces Dynamic colour with Lamp colour, and Tone only shows in Studio.

## 2. Shared foundations

### 2.1 Colour roles

| Role | Token | Notes |
|---|---|---|
| Page background | `--bg` | Mode/theme specific |
| Text / secondary text | `--text`, `--text-muted` | ≥ 4.5:1 on their surface |
| Accent + text on accent | `--accent`, `--on-accent` | Dynamic (Full by default) over the brand warm white; Rack: lamp |
| Surfaces | `--surface-1..3`, `--surface-float` | Raised layers; float = menus/popovers |
| Sunken / raised pair | `--surface-sunken` + `--shadow-sunken`, `--surface-raised` + `--shadow-raised` | A control set into its surface (a shaded well with a `--line` inset) and a plate raised on it, lit from above (owner, 2026-12-16, "more depth"): a 1px light line along its top edge, a crisp 1px contact shadow, a soft 2px/6px drop shadow and a faint light rim; never a glow. The sidebar's Track keys and the choice control (§2.17, §2.18), whose plates both add a 16% accent wash. Light theme: a faint warm well and a near-white plate with a white top edge; Studio Neutral lifts the plate without the warm tint; Studio Black keeps only the top edge and rim (a shadow does not show on black); forced colours: `Canvas`, no shadows |
| Wells and glass | `--well-deep`, `--inset-deep`, `--lip`, `--glass-fill`, `--shadow-glass` | Fields' deeper well and the open list's glass (§2.19) |
| Hairlines | `--line`, `--edge-lit` | |
| Resting depth | `--shadow-panel`, `--shadow-cover` | Neutral dark drop shadows (warm-ink and softer in light); never accent-coloured, so never a glow |
| Drawn shadows | `--drop-ink`, `--drop-depth` | For a component's own drop shadow: `rgb(var(--drop-ink) / calc(0.4 * var(--drop-depth)))`, black in dark, about half as deep in warm ink in light |
| Over a cover | `--cover-veil` | Under an icon in `--text` or `--accent`: black 45%, paper 72% in light. Never a fixed black: light's ink vanishes on it |
| Over the page | `--modal-dim`, `--toast-fill` | A dialog's dim; a toast's and a start notice's fill |
| Semantic | `--danger`, `--success`, `--warning` | Fixed, never cover-derived |

**Panel edges.** `.lit` (app.css) is the key-lit panel: `--surface-2` fill with the
`--edge-lit` rim, bright top-left to dark bottom-right. `.lit-tint` is the accent-tinted
variant (a 7% accent wash and an even 30% → 14% accent hairline, no highlight); Home's
containers use it.

**Section hook class.** Shared components mark their section body with `pane`
(plus `pane-flush` for edge-to-edge tables). No mode styles it except Rack, whose
`rack.css` turns it into a glass window inside the display unit; keep adding `pane` to
new section containers so they join the Rack's look for free.

**Page header and toolbars** (`app.css`, 2026-10-10 polish). List and collection views
(Playlists, Profiles, History, Feed) open with `header.page-head`: the `h2` title on the
left; a muted `.count` and the tools on the right, all 38px tall. Tools come from the field
family — `.search-input` for search/filter, `SortSelect` for sort, `.tool-btn` (icon +
label) for actions — never mixed with round icon buttons in the same row. In-list filters
(track lists, Artists, Albums, Playlists) fold case, accents and punctuation
(`lib/searchText.ts`): "ac dc" finds AC/DC. When nothing has what was typed, a filter shows the rows for
the closest name in the list ("metalica": Metallica) under one line, `Corrected.svelte`: "Showing results for
**Metallica**", 13px in `--text-muted` with the name in `--text` at 600. Explore says it the same way, for TIDAL's
correction and for a source's own. The collection grids (Albums, Playlists,
Profiles) put their filter box (`.search-input.page-filter`, 240px, giving way first down to
140px) just before the sort menu; the count under the title stays the collection's, and a
query that matches nothing shows a muted line in the grid's place. Albums match title or
any artist (issue #14). Playlists match playlist and folder names in the page's folder and
every folder below it (`lib/collectionSearch.ts`): a match from a deeper folder names that
folder in its subtitle ("Gym · 12 tracks"), and a muted line under the grid says when the
folders are still being searched or one failed to load. Rack skins
`.page-head > h2` as a printed label and `.tool-btn` as a light-bar key.

**List edges** (`.edge-fade` in app.css, lengths from `lib/edgeFade.ts`). Scrolling lists never
cut rows off or pass them under a frosted header: a static mask on the scroller fades the rows
out over 48px at its top and bottom. The mask never moves with the scroll, so it can't trail a
fast scroll and costs nothing per frame; a mask whose stops follow `scrollTop` lags the
compositor and restyles on every frame. Each fade grows with the scroll distance left that way,
so a list at rest, or at its end, shows every row whole. `--fade-clear` is bottom clearance the
rows scroll behind (the docked player bar): past its top edge they are hidden. The scrollbar
strip (`--scrollbar-w`, the standard thin bar's 10px) is left out of the mask. Users:

- Track tables (`TrackTable.svelte`), every one with a header: the full-page ones (`fill`:
  Tracks, Album, Playlist, Mix, ArtistAll, Save for Later) and the capped ones (Artist's Top
  tracks, the search results list). The header is a separate table above the scroller (both
  `table-layout: fixed` over one `<colgroup>`, both reserving the scrollbar gutter), unmasked
  and untinted. Fill tables clear the player bar; capped ones fade at their pane's edge.
  Compact tables (search previews) have no header and no fade.
- The queue (`QueueRail.svelte`), in every host: under its header, and above the docked player
  bar (`--queue-clear`; 0 in the card, beside a floating bar, in Mini's sheet and in Rack).
- History's tab body and ArtistAll's release/playlist/overview tabs: under the tabs, and
  above the player bar (they clear it themselves: `.main` drops its padding for `.view-fill`).
- The sidebar's scroll area: from the wordmark down, above the player bar (`--sidebar-clear`;
  0 when the bar floats over the main column only).

Virtualized lists pass `content` (their row count) to re-measure; lists of changing sections
pass `watchChildren`, which watches each direct child's size and children coming and going.

**Track table tools.** Sort (SortBar's `.quiet` buttons) and Now playing (`.locate`) share
one look: 30px, 12px/600 muted text on a soft `--surface-2` fill (55%); hover raises the fill
to `--surface-2`, adds the `--line` border, lifts the text to `--text` and turns the icon
`--accent`; press scales to 0.97. Double-clicking Now playing follows the playing track
(label "Following", `aria-pressed`, styled like the primary sort chip: accent border 55%,
accent 16% fill) and re-centres it on every track change until double-clicked again.

**Track table plays.** Rows never go disabled while a play waits for its list (2026-11-20,
issue #7): in Tracks, a playlist and an artist's All tracks, a click plays the loaded rows at
once and the rest joins the queue as it loads; a Shuffle or a filtered or sorted order waits for
the whole list, and any desktop play started meanwhile wins (a play from the phone remote does
not count yet). If the load fails, the list's Retry also adds the rest to the queue.

**Track table columns.** Every column but the number, cover and actions takes a share of the
width (title 21%, artist 19%, album 18%, optional columns 14%, time and quality 8%), so the
date, time and quality spread across the row instead of packing at the right edge (time is
left-aligned like the other shared columns; the compact list keeps it right-aligned); a table
without some of them hands the spare width to the rest by share. Tables that scroll
themselves size the same columns in their fixed layout by ratio (title 42, artist 38,
album 36, optional 32, time 22) with the quality column a fixed 92px, so the "LOSSLESS"
badge always fits, and 184px while badges show in full (detailed mode, or any local file in
the list; 112px for the short form in a table narrower than 1180px); any value wider than
its column there ends in an ellipsis rather than running into the next. Long names end in an
ellipsis and never widen their column (the full name is the tooltip). The number and cover
cells pad 18px (text cells 12px) so the row's start breathes. While the playing track is
among the listed rows, a quiet "Now playing" button (`circle-dot`, the queue's "Show the current track" icon) after the sort
controls scrolls it to the middle of the list (smooth unless reduced motion).
Favorites arrive newest-favorited first, so the Tracks page's original order is "recently
added". Row actions show on hover/focus; the heart stays visible except on the favorites
list (Tracks), where every row is a favorite. They are 18px glyphs in 32px buttons set edge
to edge, with no hover fill: each glyph's own gesture is the feedback, over `--dur-state`.
The plus turns a quarter. The playlist glyph's three lines step 1.5px right one after
another (40ms apart) while its plus pops to 1.3. The heart is the player bar's (`FavoriteHeart`):
on hover it takes the accent and beats twice (640ms), favoriting pops it, and
unfavoriting breaks it. Only the row toggled animates; a row scrolled back into view
doesn't replay it. A press sinks the glyph to 0.86. All of it is static under reduced motion. The playing row's number gives way to a 20px
now-playing mark; compact lists (search's track preview), which have no number column,
show it on the row's cover over the same dim as the hover play glyph. The Tracks count line ends in a refresh icon
(spins while loading) and, when TIDAL counts favorites it no longer serves, an
"N unavailable" info button whose tooltip and toast explain them (they can't be listed).

**Track table sorting** (`TrackTable.svelte` + `SortBar.svelte`, 2026-10-19 multi-sort spec).
Sortable headers are text buttons. A plain click sorts by that column alone; Shift+click, or the
round `+` that appears on another header's hover/focus once a sort is on, adds it as the next
level (three at most). Active headers take `--accent` and show a direction arrow (Lucide
`arrow-up`/`arrow-down`, never glyphs). When more than one level is active they also show a
small filled rank dot (`--accent` / `--on-accent`). `aria-sort` marks only the primary. Above the
table, beside the filter, the sort bar shows one chip per level:
- chips use an accent-tinted `--surface-2` fill, with the primary chip tinted more strongly;
- clicking a chip flips its direction, × removes it, and Alt+←/→ reorders;
- a quiet "Add sort" opens the shared `ContextMenu`;
- with no sort the bar is a single quiet "Sort" button.

The optional columns (Date added, Release date, Popularity, Plays) are toggled from a "Columns"
menu on the header row. Container queries on the table keep title, artist and time readable
as it narrows: the optional columns hide below 860px (narrower, a date's share is less than
a date), the album column below 700px (the title still opens it), with the actions inset
pulled in to 20px, and the quality badge below 540px.

**Settings page** (`views/Settings.svelte`, 2026-10-15 overhaul). A left category nav
(`role="tablist"`, vertical, Lucide icon + label; below 760px of page width a row that wraps,
so every category stays in sight)
beside a content column capped at 1320px. Each tab is a `.cols` grid of hand-balanced column
stacks (`.col`; two where 520px each fit, about 1060px of content, else one; `.wide` stacks span
both). Stacks keep a constant height: controls that do not apply are disabled, not removed
(EQ bands, ReplayGain sliders, AutoMix). The shorter stack's cards share the leftover height
evenly, each spreading it across its rows, so both columns always end on one line — when
adding a card, put it in the shorter stack. In System the right stack
(`.beside`: Updates, Troubleshooting) comes between the two cards left of it, so Updates is at the top right in two
columns and still second in one (owner, 2026-12-23). The page header carries a settings search
(`SettingsSearch`, a combobox over `lib/settingsIndex.ts`): results name the tab and card, and
choosing one opens the tab, scrolls the row to the middle, rings it briefly and focuses its
control. Every searchable row carries `id="…"` (rendered as `data-setting`); **a new setting
needs an `SETTINGS_INDEX` entry with that id** — a test fails if an entry's id is missing from
the page sources, and entries for controls not currently shown (Rack options, the
exclusive-mode fallback) are hidden from results. Switching tabs animates with transform and
opacity only: the nav highlight is one pill that glides between tabs (`--dur-view`,
`--ease-in-out`; first placement instant; hidden in Rack, whose keys light their own lamp), and
the new tab's cards rise in (10px, `--dur-view`) staggered 45ms down the page; reduced motion
drops the lift and the glide, leaving a quick fade. Each category is a stack of `SettingsSection` cards
(`lib/components/settings/`: icon chip, 15/650 title, optional description and header action)
holding hairline-separated `SettingRow`s — label and help text left, control right, stacked
for wide controls; a row wraps by its own width (flex-wrap), so the same row works full-width,
in a half-width column card, or in a narrow window. The page-level nav switch uses a
container query on `.settings`, not a viewport one. Controls are one family: `Toggle`/`ToggleRow` (native checkbox over a drawn switch; the
whole row toggles), `Segmented` (2–4 short choices, the Track look, §2.18; keeps the `.segmented`/`.active` hooks),
`PictureTiles` and `Preview` (choices with a picture, §2.20),
`Select` (longer lists or options with a hint line; the `SortSelect` panel recipe, flips
upward near the window bottom), `Slider` (filled track, `origin="center"` for gains, vertical
for the EQ bank), `NumberField` (clamps and writes back), `Button` (the `.tool-btn` recipe plus
primary/danger), `Notice` (info/warning/success callout). The tabs (spec
`2026-12-21-oxitide-settings-regroup-and-pictures-design.md`) are Sources, Appearance, Playback,
Connections, Storage and System. Order within a tab is by how often a setting is touched: Playback
runs Output → Equalizer → Filters & labels in the first stack and Volume leveling → Between tracks →
AutoMix in the second; Connections runs Sharing → TIDAL Connect, then Phone remote; System
keeps its tall Media keys & hotkeys card alone in the second stack. TIDAL Connect's
devices are listed in Playback → Output, with a link to its card. Sections hide controls that do not apply (fallback only while a device plays exclusive or ASIO, Dynamic
color not in Rack, AutoMix needs a crossfade). Rack skins the switch as a square lamp key in
`rack.css`.

Storage → Cache location (issue #24, 2026-12-04): `CacheLocation.svelte` shows the folder in
use as a muted path box (`--surface-1`, hairline, selectable) with **Browse…** (folder; the
system folder picker, 1.1.15), **Change** (pencil) and, when a folder is set, **Use default**
(undo) beside it; they wrap under the path when narrow. A folder picked in Browse… saves
straight away; cancelling the picker changes nothing.
Change swaps the box for a `.search-input` field with Apply (primary) and Cancel; Escape
cancels. A refusal shows as one `--danger` line under the field, which stays open. A saved
change waits for the next start, shown as an info `Notice` under the row.

**Updates (1.2.0, spec `2026-12-18-oxitide-update-flow-design.md`).** System → Updates is one
row "OxiTide ‹version›" with one status line and one action (Check for updates; Review update,
primary when not skipped; Show; Restart to update; Don't restart), a Release notes row and
the startup toggle. Dev builds add a Developer card (flask chip, a muted uppercase "Dev
builds only" header tag). The **update sheet** is the shared `Modal` with
`wide` (600px, a column: the body scrolls over a hairline footer) and an icon chip before the
20/750 title (`circle-arrow-up` review, `sparkles` What's new, `scroll-text` history; 2.0's own greeting is a screen, §2.21); no
subtitle. Versions stack with hairlines: a 15/750 version, an optional pill tag
(accent 16% fill for New / This version, `--surface-3` muted for Installed) and a chevron.
The newest is open; older ones show their summary clamped to one muted line. Each kind of
change has its name centred between two 1px rules (`--text` at 20%), 14/700, and its items
hang on a **timeline**: a 7px dot per item and a 2px line (the tone at 40%) between dots
with a 5px gap at each. Tones: New `--accent`, Improvements `--text`, Fixes `--success`;
the heading stays `--text`. Leads are bold `--text`; body text is `--text` mixed 86% with
`--text-muted`; issue numbers are small `--surface-3` chips. A "Before you update" warning is a
warning `Notice` over the list. The footer is one muted info line (or the download line
with a `progress` bar in `--accent`) above a row: a muted link on the left and buttons on
the right (quiet → secondary → primary). The **badge** is a 22px pill left of the caption
buttons (`--accent` text on accent 14%, 32% border): an icon and "Update", a progress ring
with the percentage, "Restart to update" or "After this track". Under the system frame it
is a card below Settings in the sidebar (accent 10% fill, two lines and a 4px progress
bar), an accent icon tile on the rail. Contrast themes give the pill, card and chips a
`ButtonText`/`CanvasText` border and the timeline `CanvasText`. Before you update items render
their bold leads and `code` like the list (1.2.1, BK-D3).

**Going back from 2.0 (1.2.1, spec `2026-12-19-oxitide-backups-and-going-back-design.md`,
mock v5).** When OxiTide 2.0 has converted the data, 1.x opens one small window (560×500,
native frame, not maximizable) instead of the app: the window is the dialog, filled like a
`Modal` panel (accent 8% over `--surface-float`). A 30px accent `history` chip before a 20/750
display title; no subtitle, no close button, and Escape does nothing (the window's own close
quits). The body (14px, 1.55 line height) scrolls over a hairline footer: an opening sentence
(no date), the question with the copy's date bold (the only date shown), then two lines with
14px accent icons (`rotate-ccw` what comes back, `layers` 2.0's data kept; `sparkles` for
Start fresh). Without a copy an info `Notice` says TIDAL favorites and playlists aren't
affected. A failure is a warning `Notice` with the English reason on its own 12px muted line.
Footer: an optional muted status line while it works, then Quit (secondary) and the primary
(Restore my data with `rotate-ccw`, Start fresh, or Retry with `rotate-cw`), both disabled
while it works; the primary takes focus. The words were simplified with the owner after the
Sandbox smoke (2026-12-19): "converted" stays, the date sits in the question.

Phone remote card, Linux firewall (2026-11-05): when the status reports an active `ufw` or
`firewalld` that does not (or may not) allow the port, a warning `Notice` inset below the card's
rows names the firewall, says why a phone needs the TCP port, and shows the command as selectable
12px `code` beside a `Copy` button (label turns to "Copied"). When the rules already allow the
port, the footer's firewall line says so instead of the generic hint. Audio device picker:
`sysdefault:` entries read "<card> (ALSA default, may resample)", apart from the
"(direct hardware)" entry for the same card.

TIDAL Connect card (Settings → Playback, V2 M6b T58; `settings/ConnectSettings.svelte`, Lucide `cast`
chip): existing rows only — *Show Connect devices* (`ToggleRow`; the Windows Firewall line moved to the
output menus' Connect section, §2.16), *When I quit while casting* (`Segmented`, three choices; the help line turns into the "may stop after a while" warning
while *Leave it playing* is chosen), *Known devices* (a stacked row: the phone remote's paired-phones
list recipe, hairline-bordered with `--radius-control`, a muted Lucide `speaker` and the name in 600,
a secondary *Forget* button; muted 13px text when empty), *Keep a cast log* and *Copy cast report*
(`Button` with `copy`, confirmed by the usual success toast). A hairline footer in muted 12.5px, the
Phone remote card's recipe, says what does not apply while casting. Until the first read answers, the
controls show the defaults, disabled. No new tokens, no mode branches.

Streaming quality restores **Low** with the hint **HE-AAC 96 kbps** in the existing
Select, alongside High, Lossless (still the default), and Max. Saved `low` preferences
are preserved on load. Compact badges stay **AAC** for served Low streams; detailed
readouts show the served bitrate. No new styling, animation, or background work. The
player bar's quality plate (Atmosphere §3) also switches the tier from a menu, with the
same four tiers.

**Output device list** (`settings/OutputDevicePicker.svelte`, spec
`2026-11-05-oxitide-output-device-picker-design.md`). The Output card's "Audio device" row is
stacked and holds a list instead of a Select, with one look in every mode and no mode branches:
- **Order:** a System default row ("Follows the system · now …"), then group labels (11/700
  uppercase, 0.06em, `--text-muted`) for Windows audio, Sound cards and ASIO, connected
  devices before unplugged ones.
- **Group height:** the selected device always sits first in its group, outside the scroll,
  and the group's other rows scroll under it: pinned devices first (pin order, no extra
  styling), then the rest, then unplugged ones. That scroller is capped at 216px under a
  selected row (about three and a half rows) and 280px otherwise (four and a half), so the
  cut row says there is more; it uses the thin shared scrollbar. This keeps the Output card
  near its neighbours' height, so the Playback columns don't stretch.
- **Rows** (min 52px, radius 10px; hover `--surface-1`):
  - an optional bare 18px icon in `--text-muted` (accent when selected), shown while Device
    icons is on. It has no plate on purpose: the card headers' icons sit on plates, and the
    device icons must not read as more headers;
  - the name (14/600, ellipsis; the tooltip is the system's full name). There is no
    capability tag: almost every device can play bit-perfect, so a tag on each row said
    nothing (removed 2026-11-05);
  - one muted line (12.5/500) saying how it connects: USB, HDMI, Internal, Bluetooth,
    "Always exclusive" (ASIO), "Wrapper over Windows audio", or "Not connected";
  - a pin button (`--text` when pinned, else shown only on row hover or keyboard focus) and a
    ⋯ button.
- **Selected row:**
  - a 45% accent ring, a 7% accent wash, and the icon tile in the accent;
  - below a hairline: the row's Shared | Exclusive `Segmented` (ASIO says "Always exclusive")
    on the left, and on the right one muted, tabular line of what the device can do: "Up to
    384 kHz · 32-bit, hardware volume". Its numbers are `--accent` at 700, since the detail
    belongs to the selection, and the units stay muted. What is playing now stays the player
    bar's to say (no "Now …" line here);
  - the detail rises in over `--dur-state` (none under reduced motion).
- **⋯ menu** (the shared ContextMenu; right-clicking a device row opens the same menu at the
  pointer, and a second click on ⋯ closes it): Edit…, Pin / Unpin, Hide / Show (disabled with
  a reason on the selected device). Nothing else, so the menu stays short.
- **Edit output dialog** (`settings/DeviceEditDialog.svelte`, the shared `Modal` the playlist
  and folder edits use): a Nickname field whose placeholder is the device's own name (saving it
  empty brings that name back), then, when device icons are on, an Icon radio grid of labelled
  tiles (`auto-fill`, 88 px min): Automatic (shows the detected icon), Speaker, Headphones,
  DAC / Amp, Monitor, TV, Laptop, USB, Bluetooth, Lines and No icon. The chosen tile takes an
  `--accent` ring and glyph on a 14% accent wash; arrows move the choice. Cancel / Save; only
  changed fields are saved.
- **Unplugged and hidden rows:** an unplugged row dims its tile, name and line to 50% and shows a
  plug icon. Hidden devices and HDMI outputs with nothing attached drop out of the list, with
  "N hidden · Show" and "HDMI 2: nothing connected · Show anyway" under it.
- **Accent** is used only for the selection (including its detail's numbers), the active
  segment and the Device icons switch.
- **Playback tab balance:** Crossfade sits in the right column above AutoMix, which builds on
  its length. The left column is Streaming, Queue, Output and Volume leveling.
- **Below the list:** "If exclusive fails" shows while any device is in Exclusive (one setting
  for all), then a Device icons toggle row.

**Sidebar sources block** (spec `2026-12-09-oxitide-sidebar-sources-design.md`): one ordered
list of sources with exactly one open, shown Stacked (the default) or as a Switcher, each
source's pages arranged with a line. My Collection's old edit mode became the block's Arrange
mode. The look is in §2.17.

**Page frame:** the main scroller pads every page `90px 28px` (`--page-top` on `.main`:
32px of frame plus 58px of air above the title), with the floating player's clearance at
the bottom. Now Playing is a full-window composition and keeps a bare 32px top. Page
heads scroll with their page (Profiles included, so its search and sort fields never sit
over the portraits).

**List rows** (track tables, the queue rail, History and the stats lists): the hover,
playing and selected tints are `--row-wash` on the shared `.row-wash` class (`app.css`),
a gradient that fades in over the row's first and last 40px like a glow instead of
ending in a hard edge. Track tables inset the number 14px (`--row-inset`) and the
action buttons 72px (`--actions-inset`; 20px in a table under 700px) so neither sits on the
faded edge. Their row hairlines follow Settings →
"Row separators" (`ui.row_separators`, default on, the root's `data-row-lines`); off makes
them transparent, so row heights stay the same.

**Autoplay in the queue rail:** the first upcoming Autoplay suggestion gets 26px more room
above it, like the current-track gaps (the rows below shift by transform; the virtual
list stays uniform). An 11px/600 uppercase "Autoplay" eyebrow in `--text-muted` sits in that
room, followed by a `--line` hairline. It is shown once, the gap closes during drags, and
rows keep their normal look. The phone queue pages its rows, so each suggestion's artist
line starts with "Autoplay ·" instead. The player bar's From line reads "From Autoplay",
with no link.

**Page titles** (a page's own `h2`, bare or in its `.page-head`; Home's greeting and the
Tracks and artist-catalogue heads read the variable in their own styles) are 46px (`--page-title-size` on `.main`, line-height 1.1) in the display face. Section
headings stay at 20/600; detail-page headers (album, playlist, artist) have their own
scale. Rack's display is also `.main` but resets both variables (`.main.rack-main`), so it
keeps its own page padding and small title labels (`rack/DESIGN.md`).

**Detail headers** (`DetailHeader.svelte`: Album, Playlist, Mix, Track radio) put the cover beside one
column as tall as the cover: the Play/Shuffle row (raised keys, §2.19; with the playlist's search:
a 48px key like Shuffle that widens into the field well while open) sits on
the cover's bottom edge, and the title block sits 28px above it, 10px apart top to bottom:
stats (counts like "702 TRACKS" and "2 FANS" in `--accent`), the byline, then the title
(`clamp(30px, 3.6vw, 48px)`) directly over the buttons; a long title fades out at its right edge (no ellipsis), slides along on hover with each edge
fading where letters are hidden, and shows its full text as a tooltip (`lib/marquee.ts`, as
the player bar's lines; 36px fade). The kicker (PLAYLIST / ALBUM / MIX) runs vertically down the cover's right
edge (reading top to bottom), centred on it. The page's actions (Edit, Favorite, Share, More, …) sit at the
row's right end, level with Play. Nothing sits under the cover, so the track list starts
right below it. The header is a size container and fits narrower columns in steps: below
1000px the cover is 240px (32px gap); below 840px it is 200px and the actions drop under
Play/Shuffle, the cover's bottom edge on the actions row; below 520px (a docked queue in a
small window) the cover, the text and the actions stack. Rack's smaller `--hero-size` caps
each step.

**Artist hero counts** (`ArtistHero.svelte`): beside the name, a two-line stack, "346 FANS"
over "877 LISTENERS" (12px 600, 0.08em, uppercase, `--text` at 82%), each number in
`--accent` like the detail headers' counts (the same colour as Play, from what is playing).
The stack's bottom line sits on the name's baseline (`align-items: last baseline`), so the
stack stays within the name's height; when the row wraps, it drops under the name. Fans are
TIDAL's followers (the public API); listeners come from TIDAL's web artist page and are
best-effort, so the second line is simply absent when that read fails or the count is 0
(TIDAL's own header labels its listeners "fans"; OxiTide shows both under their own names).
A Local artist, with no TIDAL profile, keeps its one stats line ("2 albums").

**Track radio** (`views/Radio.svelte`, route `{ name: "radio", id }` with the seed track's
id) is laid out like a mix page. The kicker is TRACK RADIO, the title is "{track} radio",
the byline is the seed track's artists, and the cover is the seed track's album cover. It
has one action, Add (the station to a playlist). The station is cached like a mix, so going
back to it shows the list that is playing. Every Track Radio menu entry (track rows, the
queue, the player bar's track, History's top tracks) opens this page instead of playing.
Home's radio cards still play at once. Plays from either are credited "From {track} radio",
and that line links back to this page.

**Collection grids** share one recipe: `repeat(auto-fill, minmax(160–168px, 1fr))`, 12px
card padding (Mixes, Feed releases). The two library collections, Playlists and Albums,
use an `18px 14px` gap, 10px card padding and a 15/600 title over a 13px subtitle.
Playlists has large tiles, `minmax(210px, 1fr)` (about six across a wide window); on
hover its cards get no fill, only the cover's lift and zoom and the Shuffle/Play buttons. Albums
sets eight across inside an extra 24px side inset, with container queries stepping down
one column per ~160px of width so that tiles stay at about 140px or wider. Their headers carry
the count under the title (`.title-block`: 14px at 62% text, 2px below) and a sort select (Albums: Recently added, Release date, Title A–Z, Artist A–Z), and
a sort change glides the cards to their new places (`animate:flip`, 320ms, none under
reduced motion).

**Home's Rewind card** (`RewindCard.svelte`) links out to TIDAL's year-in-review site while
TIDAL's feed carries it. It is one wide row under Jump back in (at most 560px): an 88px cover
(the year's history-mix artwork, `--radius-card-sharp`, the media-card ring and shadow; a
`sparkles` icon in `--accent` when there is none), an accent uppercase eyebrow, a 17px
title, a muted hint, and a trailing `external-link` icon. It sits on `--surface-1` with a
`--line` border; hover and focus raise it to `--surface-2`, warm the border toward
`--accent` and lift the cover 2px. **Your listening history** (TIDAL's all-time, yearly
and monthly mixes) is an ordinary mix carousel between Recently played and Made for you;
its View all opens the `section` page (`source: "listeningHistory"`). Rewind and yearly
mix covers come from `rewind.tidal.com`, which the CSP's `img-src` allows.

**Media cards** (`MediaCard.svelte`: Home, Explore/For You sections, Mixes, Playlists,
Albums, Artist, Purchases) share one card. Variants: `tile`, `carousel` (210px), `mini`
(148px), `row`. Inside a `Carousel` the `carousel` and `mini` cards size to the row
instead: a container query picks a whole-card count, and each card takes the width that
leaves 0.4 of the next peeking past the edge (190–220px and 136–152px at usual widths),
under the row's 72px edge fade. Every cover carries a 1px `--line` ring and `--shadow-cover`. Playlist
covers keep sharp corners, and the old offset "stacked sleeve" box behind them is gone.
Records (release type `ALBUM` or `EP`, `media.isRecordRelease`) have fully square covers
(radius 0) everywhere they show as albums: cards, the album page header, search rows.
Singles and releases of unknown type keep the card radius. A single's card also says so
before its artists or subtitle ("Single · Old Gods of Asgard"); an unknown type gets no label.
Hover: the card's own cover colour (`--card-tint`, a registered colour, from
`lib/coverTint.ts` → `analyze_cover`, prefetched as cards scroll into view; Local's album and
artist cards too, from their `local:` cover, V2 M6 T48) spreads from
the cover and blends into whatever the card sits on; the cover lifts 3px with a deeper
shadow; tracks and cards that start playback (`playButton`) show an accent play button at
the cover's bottom-right. **Collection cards** (albums, playlists, mixes, inside a routed
page that provides `lib/cardActions.ts`) split into separate targets: the cover (the tab
stop) and the title open the page, the artist names link to their pages (`ArtistLinks`,
from `artist_refs`; otherwise the plain subtitle), the accent button at the bottom-right is
a real button that plays the collection, and right-click / Shift+F10 opens a menu (Play,
Shuffle, Play next, Add to queue, Add to playlist, Favorite for albums, Go to artist, Copy
link). Tracks, artists and action cards (`playButton`, e.g. Home's radios) stay one
button. Feed releases keep their own card (`FeedTimeline`), whose
hover is still `--surface-2`; the whole card opens the album, and the same accent play
button (a sibling laid over the cover's bottom-right) plays it. **The Artists pages**
(TIDAL's Profiles and Local's Artists; the 2026-12-18 redesign, which replaced UP plan T6's
outline letters and rail) take their layout from the sort. **Date added** (TIDAL's default; Local
newest first by the day an artist's first track arrived) uses Albums' shelf (`ArtistGrid`: 24px
inset, eight columns stepping down by container query, 18px by 14px apart) and draws each artist
as a round portrait (`ArtistRecord`; the name centred under it on up to two lines, the whole name
on hover); in Rack only (`appearance.vinylRecords`) it is a **record** (portrait as the label on a
vinyl disc; `--vinyl*` material tokens, black in every theme). Hover only zooms the image inside
its circle and underlines the name like a `NameLink` (no card wash or lift). Dates have no
letters, so the grid has none. **Name A–Z and Z–A** (Local's default) are an index with a panel
(`ArtistIndex`): a 300px list on the left and the panel beside it, 24px apart, running to the page's
right edge under the header's controls (2026-12-22; it stopped at 880px before); below 760px of page
(the queue dock on a small window) the panel gives way and the list stands alone. The list's
sections each have their letter in a 34px column of its own, so letters never collide whatever
the window: the display face at 800, 22px, `--text` at 40%, sticky 8px from the top while its
section scrolls by, and a hairline (`--line`) with 8px either side between sections. Sections are
"#" first (a name that starts with a number or a symbol, in number order), A to Z, then a globe
for every name in another script; a leading "The" files under the next word and is set lighter
(500, `--text-muted`), and a Latin letter with no plain form files under the letter it sorts
with (Ø under O, Ł under L). Each row is a 40px portrait and the name (14.5px 650, up to two
lines), 6px 10px padding, 10px corners; hover is `--surface-1`, and the artist the panel shows is
an accent wash (16%) with a 1px accent ring (28%). The panel follows the pointer once it rests
90ms on a row, and the keyboard's focus at once; a click opens the artist's page. Arrows, Page
Up/Down, Home and End move between rows (one tab stop, roving), and a typed letter jumps to its
section. A section's letter opens the **jump** (`LetterPicker`) over the list's visible part:
every section as one big letter, four across in 62px by 64px keys (the display face at 800,
40px, its artist count under it at 11px 650 `--text-muted`), always the same 28 keys ("#", A to
Z, the globe), so each sits in the same place every time. A section with no artists is `--text`
at 16% and cannot be picked; the section it opened from takes `--accent`; hover is a
`--surface-2` pill. Its sheet is `--bg` at 80% with a 6px blur, a hairline and
`--radius-sheet`, rising in from 98% (none with reduced motion). Arrows move, Enter picks, Esc
closes; picking scrolls the section to the top and focuses its first artist. The **panel**
(`ArtistSpotlight`), sticky 16px from the top, is the artist page hero at panel size: the
palette tint (Dynamic colour), the blurred photo (backdrop art) and the scrim, under a 140px
portrait, the "Artist" kicker (11px 700, 0.14em, uppercase), the name in the display face at
34px, Local's counts (13px `--text-muted`; tracks alone for an artist with no album of its own),
and Play and Shuffle as the header's raised keys (§2.19) at 40px, with Open as quiet text beside
them. Under them its albums, uncropped (60px covers, two across, one under 420px of panel, a lone
album over the row): up to eight, Local's oldest first, then *View all*. Its tracks are the user's
most played for Local once three have been played (from the play history, with each one's play
count), before that simply its tracks, album by album from the oldest; TIDAL's top tracks for TIDAL.
From 1020px of panel (a container query) the tracks stand in a second column of equal width, 40px
apart, level with the kicker; as many as reach about as low as the albums (7, 9, 11 or 14 for one to
four rows of albums). Narrower, they go under the albums, and the panel keeps to four albums and
seven tracks. With one album the rows leave out its name. Small headings are 11px 700 uppercase
`--text-muted`. While an artist's albums load, four quiet 68px placeholders hold their place.
Play plays TIDAL's top tracks, or every Local track of the artist in the panel's order; a track plays
from itself. **Opening** an artist (Open, *View all* on Local, or its row) grows the panel into the
artist page's header over 440ms (Now Playing's morph curve): the portrait, the kicker, the name, Play
and Shuffle travel to their places there, the panel's albums and tracks dissolve in the first 130ms,
and what only the page has (the counts, the bio, the heart, the shelves) fades in after 170ms. With
reduced motion, or no panel on screen, the page arrives as any other.
An artist with no picture but four album covers of its own (Local) shows them as a
2×2 collage in the circle instead of one cropped cover, with a gap between the covers (2.4% of
the portrait, at least 1px, the room's `--bg`) so they read as four records; and so does its
page's 260px portrait (`ArtistHero`'s `covers`); the hero's blurred backdrop and tint keep the
first cover. An artist with neither shows the initial of the name it files under (the display
face at 800, 42% of the circle, `--text-muted` on `--surface-3`) instead of a music note
(`ArtistPortrait`, shared by the grid, the index and the panel). Both pages remember their sort
under the track lists' setting ("Remember sorting").
The account's **own profile** leads the page: the same record, captioned with the name over
a muted 12px "Your profile" line. It is first in the grid in Date added, and the first row of the
index, with no letter, in name order. It does not wait on the favorites: while they load, or
if they fail, it stands in that same first place with the `Loading` line or the error 18px
below it. It opens the artist that is the profile's page. TIDAL
keeps no separate user page, so an account without one gets a static card that does not
react to hover. That artist page's hero kicker reads "Your profile". An "Edit profile"
action (pencil) takes the place of the Favorite heart and opens the **profile editor**
(`ProfileEditor.svelte`), a `Modal` 460px wide. It shows the `Loading` disc while the
profile loads, then the form rises in (`.arrive`). Fields are 16px apart, each under a
13px semibold muted name. Every text field uses the app's field recipe (`.search-input`'s
look: `--surface-2`, `--surface-3` on hover, a soft accent wash, border and glow on
focus, no outline ring). A prefixed field (the username's "@", a link's logo) is the
same box around its prefix and a bare input.
- **Media panel** first: one `--radius-card` panel (`--line` border, a faint
  `--surface-2` fill) holding three rows, Profile picture, Banner and Logo, split by
  hairlines. Each row has a thumbnail in an 84px column, then the name (semibold) over
  a muted 12px "PNG or JPEG", then its tools at the right edge. The thumbnails are a
  56px circle for the picture, an 84px-wide 16:9 frame for the banner (covering; TIDAL
  shows its 16:9 cut), and an 84×30 frame for the logo (contained). An empty slot shows a muted icon: a person for the picture, an image in
  a dashed frame for the others. The tools are 32px square `.tool-btn`s: a pencil to
  change, or a plus to add when the slot is empty, then a trash can to remove. The
  remove button's hover tints it `--danger`. Both name their action in a tooltip. A
  newly picked image fades and scales in (0.94 → 1, `--dur-state`). The picture is
  cropped to a square on save, unannounced.
- Name.
- Username (TIDAL's `handle`), with a muted 1.15em semibold "@" inside the field.
  TIDAL's rule, "Use only the letters a-z, numbers 0-9 and underscores.", is the
  placeholder. While the name breaks it, the field's border and glow turn `--danger`,
  and the rule shows under it in `--danger`.
- Saving a username change first asks "Save username?" in the same dialog: "Your
  username will be @…" (15px semibold), then TIDAL's note about updating links
  elsewhere, with Cancel/Save.
- **Cancel and Save** follow the app's dialog pair (Playlist rename): 36px tall, 600
  weight. Cancel is a quiet outline on `--surface-2`; Save is the `--accent` fill
  with `--on-accent` text. Save stays disabled until something changes, and while the
  form has a problem.
- TIDAL's own link to the profile (`tidal.com/browse/artist/{id}`) is not shown.
  TIDAL re-adds it to every profile, and the hero's Links list leaves it out too.
- A new picture shows at once from the upload's file URL
  (`profilePicture.svelte.ts`), until TIDAL's artist record stops showing the picture
  it replaced.
- The banner and logo are written to TIDAL only; artist pages don't show banners or
  logos yet.
- Bio (a 4-row textarea). It is read-only, with a link to TIDAL's editor, until the
  profile has a bio.
- Links: one field per row (8px apart), with a 15px muted mark inside it (the site's
  `BrandIcon`, else a globe), then an x beside the field to remove the row. New rows
  rise in. Under the list (6px further off once it has rows) come a 32px "Add link"
  `.tool-btn`, then one quick-add per social field the form lacks (Instagram, TikTok,
  Facebook, X, Snapchat, TIDAL's order). Each quick-add is the bare 17px brand logo,
  muted, with no box; on hover it turns `--text` and lifts slightly (1px up, 1.08
  scale). A quick-add adds a
  fixed field for that site, focused, labelled with the site and taking "Username or
  link", and hides while the field exists.

Problems with the form show as one `--danger` line above Cancel and Save, and so do
TIDAL's own rejections, such as a taken handle. With nothing to list, the page's empty
state says "Your profile is empty".

Any artist owned by a TIDAL user (`user_id`), the own profile included, shows a **Public
playlists** carousel of playlist cards between Appears on and Similar artists.

**Page-link tiles** (`PageLinkGrid.svelte`: Explore's genres, moods and decades, and the
same rows on linked pages). TIDAL sends these without artwork, so they are not cards: a
wrapping grid (`minmax(176px, 1fr)`, 12px gap, never fewer than two columns, so the phone
remote uses it as is) of 2.2:1 tiles. Each tile is a two-stop
OKLCH wash over `--surface-2` inside the lit edge, with the hues hashed from the name
(`lib/pageLinks.ts`, so a genre keeps its colour) and lightness/chroma/alpha from the
`--link-wash-l/-c/-a` tokens (dark default; lighter and paler in light theme; thinner in
Instrument; dim and near-neutral in Rack). A record's edge rises from the bottom-right
corner in the same two hues; on hover the tile lifts 2px and the record shifts in. Names
sit bottom-left at 15/700; a row made only of decades sets them as 30px display numerals,
centred. Every page-link row uses tiles, even when it carries image ids (they are not
square covers).

**Explore header**: the title keeps the page-title step; under it the search field is
the page's centred hero (48px, `min(680px, 100%)`, the field well of §2.19), then one centred row of
pill chips the same width (recent searches with the history icon, top artists from
listening history with the user icon); chips that would wrap are clipped by the row's
fixed height. With a scope switch they rest beside its lip instead (Scope switch below). Untitled quick-link rows (New, Top, HiRes, …) follow "New to you".

**Search entry points** (spec `2026-11-17-oxitide-search-discoverability-design.md`): the
sidebar's Explore item uses the `search` (magnifier) icon, tooltip "Explore and search
(Ctrl+F)". Home shows the same field (`SearchField.svelte`, `compact`: 40px, 14px text,
up to 560px) opposite the greeting: the greeting on the content's left edge, the field
on its right edge, both centred on the title's line (the prompt stays under the title). A
page under 760px wide (container query on `.home`) stacks it under the greeting. It has
no panel of its own and no chips. Submitting opens Explore's results. Settings →
Appearance → Window layout → "Search bar on Home" hides it (on by default). Every mode styles
both fields through `.search-input`.

**Search results** (`SearchResultsView.svelte`) replace the old all-in-one lists. While a
search shows results, the suggestion chips give way to type chips (All · Tracks · Albums ·
Artists · Playlists, only types that have results; the chosen one is accent-filled). The
**All** overview has three parts. The whole Explore page (title, browse rows and results)
is capped at 1680px and centred, so the title shares the results' left edge; the header's
bottom margin drops to 4px while searching, so the results' own heading margins set the
gap under the chips. A typo that finds only its top hit (no tracks) searches again under
the top hit's name (`searchCorrecting`); a centred 13px muted line under the chips says
"Showing results for **name**", and paging uses the corrected query.
- A **Top result** card (`SearchTopHit.svelte`): TIDAL's `topHit`, or else an artist whose
  name equals the query once case, accents and punctuation are ignored. It sits in a fixed
  380px column, 48px from the tracks, stretched to the height of the track preview, under
  a left-aligned heading like "Tracks". The card is a soft panel (20px padding) washed
  with the cover's own colour (`coverTint`, the accent until it arrives; 30% fading to
  8%, then `--text` at 4%), with a `--text` 4% layer on hover. Its content is centred in
  both axes: the cover (150px round for artists, 136px otherwise) lifts 3px on hover,
  then the display-face title (28px for artists, 24px otherwise, clamped to two lines),
  then a kind pill with the artists and a year, album or track count. The 48px accent
  Play button sits on the cover's bottom-right edge at rest (its glow comes up on hover).
  Play plays an artist's top tracks.
- **Tracks** beside the card: a compact `TrackTable` (`compact`). It has no toolbar,
  header, number or quality column, and no rules between rows. Rows are 10px taller than
  `--row-height`, with an inset cover rounded to 4px. The artists sit under the title;
  title and album share the width 55/45, and the album column drops out (a container
  query) once the list is under 640px. It shows five rows (eight when there is no top
  result). "See all" sits at the row's end before Shuffle and Play all, as in the
  carousel heads. A container query on the overview stacks the card above the tracks
  below 820px. A play from the preview queues every loaded result track.
- One `Carousel` row each for Artists, Albums and Playlists (`MediaCard` carousel cards,
  "See all"), with the top result's own type leading and 24px between rows. The Artists
  row moves artists with no image at all (bare credit-only profiles) to its end.
  Carousels (here, on Home and on Artist) fade the last 72px of a side that has more
  to scroll, and their cards size so a part of the next card always peeks under it.
A single type shows its full table, or a `minmax(168px, 1fr)` tile grid, and pages in
50 more per "Load more" (`search_type`).

**Scope switch** (UP-D1; `SearchScopeSwitch.svelte`, owner pick "A3 · Lip" of 2026-12-08) hangs from
the middle of the search field's bottom edge, before anything is typed and while results show: **All**,
then one button per enabled source that searches, in the source list's order, each with its Settings →
Sources icon (All `library`, TIDAL the `tidal` mark, Local `hard-drive`).
- **The lip and the field are one outline** (owner smoke, 2026-12-08: a lip laid over the field looked
  patched on). Explore draws them itself (`.outline`; the input is `SearchField`'s `frame={false}`,
  clear) as one CSS `shape()`: the field's `--radius-control` corners, a 9px concave fillet each side of
  the lip, the lip's foot with 16px bottom corners. One shape, so no hairline crosses the join and the
  translucent fill never doubles; the line is the shape less itself 1px in, and the lip's edges are
  rounded to whole pixels so it stays crisp. The light sits behind both.
- **The well** (2026-12-18, owner: the search bars take the fields' look, §2.19): the shape is drawn
  as the field recipe, field and lip together. A `--well-deep` fill; the shade (everything outside
  the shape, 1px lower, in `--inset-deep`, blurred 1.5px like the recipe's 3px inset shadow and
  clipped to the inside, so it follows the fillets too); the 1px `--line`; and the lit lip (the shape
  1px lower, less itself, in `--lip`). Hover washes the fill with `--surface-1`.
- **Focus** (owner pick "A + B's light", 2026-12-08; the ring 2026-12-18): the line becomes the
  well's 1.5px ring in the scope's colour (`--tone` at 70%; All `--text-muted`), and the scope's light
  rises. An inward wash of the colour (`--scope-bleed`) went with the glows. The outline is the focus
  ring: the input draws none (contrast themes keep a `Highlight` ring).
- **The pocket** (owner idea, 2026-12-08; it replaced the recent-searches dropdown, which looked out of
  place over the lip): for as long as the field has focus, typing included (owner, 2026-12-08:
  opening and closing as matches came and went was busy), with or without recent searches (owner,
  2026-12-19: with none, after the clear-all, the field stayed shut while active), both of the
  lip's sides slide out to the field's sides (`--dur-view`) while the foot's 16px corners ease to the
  field's `--radius-control`, so the open shape's bottom corners match its top ones; then the steps
  they leave (the field's corners and the fillets) straighten into one line each (`--dur-state`,
  starting at 0.75 × `--dur-view`): both recesses become part of the field, the recent searches left
  of the keys and the artists right of them, which stay while typing. With no recent search the
  pocket lists nothing: the artists resting on both sides stay put and the outline opens round them,
  with no ×. It closes on Enter, a pick, Esc or leaving the field, and runs back, straightening
  first. Esc closes it and keeps focus in the field; a click on the field opens it again. In the
  pocket the recent searches are the recess's words (below) on the very same pixels, so they stay put
  while the outline opens and closes round them, as the words after the lip do (owner smoke: a fade
  out and back in read as a blink); they hand over at once both ways. While typing, every recent
  search stays listed, the ones that match first (owner smoke: an empty list read as a bug). They
  scroll sideways with a 12px fade at the end when they don't fit; then the clear-all ×, which fades
  in at 0.7 × `--dur-view`. With reduced
  motion the shape changes at once and only the content fades. Home, which has no lip, keeps the
  dropdown.
- **The thumb** is a pill one column wide (the options are equal columns, so it moves by index in CSS,
  never by a measured width). It is the choice control's raised plate (2026-12-18, owner, §2.19: a
  22% `--tone` fill and a 42% inset ring before): `--surface-raised` with `--shadow-raised`, washed
  with the picked source's colour (22% `--tone`, an inset shadow so it fades with the shadows), and
  the picked option's icon in `--tone`. On All it is the plain plate. It glides over 1.5 × `--dur-view`.
- **Source colours:** `--source-tidal` (#5ecde4; light #0e7489) and `--source-local` (#e0a062; light
  #985718) in tokens.css / themes.css. `data-source-tone="<kind>"` maps them onto `--tone` (app.css); a
  source with no colour of its own takes `--text-muted`. Fixed, not the cover accent, so the sources stay
  told apart whatever is playing.
- **The field** swaps its magnifier for the picked source's mark in `--tone` (the glyph pops in: scale
  0.55 and −25° to rest over `--dur-view`); All keeps the magnifier. The placeholder names the scope
  ("Search TIDAL", "Search Local", "Search your sources").
- **The scope's light** (AR-11, `ScopeLight.svelte`): a soft patch per source behind the field (34% `--tone`, blurred 30px),
  spread across it on All (TIDAL's left, Local's right). A picked source's patch glides to the centre
  and widens over 3 × `--dur-view` while the others fade. It rests at 60% opacity and rises to full
  (scaled 1.12 × 1.25) over 2 × `--dur-view` while the field after it has focus. It moves only on a scope
  change or that focus; with reduced motion it fades instead of gliding or growing.
- **The suggestions rest in the recesses** either side of the lip (owner smoke, 2026-12-08), level with
  the lip's keys and outside the outline: the recent searches before it, the suggested artists after it
  (with no recent search yet, the artists split between the two). A tray over the lip's rows takes the
  slab's columns (`subgrid`); the wings' columns are `minmax(0, 1fr)`, so a long name never pushes the
  lip off centre. **Words, not chips** (owner pick "B, with icons", 2026-12-08: bordered chips read as
  scope keys): the recent searches open with the `history` mark (13px, `--text-muted`) and the artists
  with none (owner, 2026-12-19: the person mark added nothing, and without it a second name fits more
  often), then the names as plain 12.5px words at 88% `--text` with a faint underline (22% `--text`, 3px offset), a muted
  dot between them; hovered, focused or picked with the arrow keys, a word takes a 16% `--tone` wash and
  a 70% `--tone` underline. A name is cut at 170px. The side before the lip starts under the field's
  icon (17px in: the mark, or the first artist); the one after ends as far from the field's other side.
  Each side keeps the whole names that fit in its one row (a dot and its word wrap together; a name
  that would be cut is left out with the ones after it, in CSS). Under a 560px field (a container query on `.search-block`)
  they go back to one row under the lip. Without a scope (one source), the chips stay a row of pills:
  a recent search's keeps its `history` mark, an artist's is the name alone (12px each side).
  The type chips while searching stay a row under the lip, 6px further down so it has room of its own.
- **Rack** keeps its light-bar keys in their tray: no drawn outline, thumb or light; the field is the rack's
  readout, the keys a row under it, and the suggestion chips a row under them (rack.css). **Contrast themes:**
  the picked option takes `Highlight`.

Only the sources in scope are asked. With one source that searches there is no switch and the search is
that source's alone.

**Home's launcher scope** (`SearchScopePills.svelte`, owner pick "B2" of 2026-12-08) sits inside the
field's end, so Home's masthead stays one row. It holds the same options and remembered scope as
Explore's, and a submitted search opens Explore on it.
- **The pills:** in a recess of the field (2px padding, `--bg` at 40%), each option is its 14px icon on
  a 26px pill. Only the picked one opens its name (12.5px/600; the width opens over 1.5 ×
  `--dur-view`, capped at 80px) on Explore's raised plate (2026-12-18; a 26% `--tone` fill before):
  `--surface-raised`, `--shadow-raised` and a 22% `--tone` wash (plain on All), with its icon in
  `--tone`. The others name themselves in their tooltip and accessible name.
- **The field** is then drawn as a box (the `.search-input` well, §2.19) around a bare input, followed
  by the × and the pills, so they never cover the text. Its focus is Explore's: the well's ring in the
  scope's colour (`--field-ring`) and the light's rise. It has no drop shadow (a well is sunken; the
  panel shadow went on 2026-12-18), nor does the field without pills.
- **Shared with Explore:** the field's icon and colour follow the scope, and the scope's light
  (`ScopeLight.svelte`, AR-11) sits behind the field in `.home-search`.

**The field** shows a × at its end while it holds a query; it empties the field and keeps the focus. Esc
does the same once the recent-searches list is closed. **Explore keeps its last search** for the session
(`lib/lastSearch.ts`): opening Explore with no query (the sidebar, Ctrl+F) shows that search again, its
type and scope included, and emptying the field forgets it.

**Top blocks** (`SearchTopView.svelte`), the All scope, stack one block per source in the switch's order.
Each heads with the source's mark (18px, in its `--tone`, as on the switch) and name (the section heading) and a *See all* that switches to its scope. Its body is the source's
best few: five tracks in a compact table, then Albums and Artists carousels of six. A source that
cannot answer, or whose answer failed, says so in its own block (`SourceNotice`): one 13px
`--text-muted` line, the message below it at 12.5px muted when the source gave one, and *Retry* where
the failure can be retried. Nothing in a block spins without an answer coming. An empty block reads
"No results for …".

A **source's own tab** shows the same rows whole: eight tracks in the preview with *See all*, then
the full Albums and Artists carousels. Its type chips (All · Tracks · Albums · Artists, only the types
with rows) take the filled style of the TIDAL tab's, and a single type shows its whole table or tile
grid.

### 2.2 Type

- Display: the UI face itself (`--font-display: var(--font-ui)`), set apart only by
  `--display-weight` (750) and `--display-tracking` (−0.015em), so titles follow the
  Typeface pick. No serif and no synthesized italics (Manrope ships upright only).
  The sidebar wordmark is fixed Manrope 800 (+0.01em). Rack uses **Manrope 700** for titles.
- UI: Manrope (default) / Inter (Instrument default) / System / Custom, user-selectable;
  fallback always ends in `system-ui`.
- Scripts (v1.1): Manrope and Inter ship Latin, Latin Extended, Cyrillic (+ext) and Greek
  subsets, each a `@font-face` with its `unicode-range`, so a subset loads only when text
  uses it. CJK is not bundled: the fallback is `var(--font-cjk, system-ui)`, and
  `:root:lang(ja|ko|zh-Hans|zh-Hant)` in `tokens.css` sets `--font-cjk` to the system CJK
  faces (Yu Gothic UI / Malgun Gothic / Microsoft YaHei UI / Microsoft JhengHei UI, then
  Noto Sans CJK). Latin in CJK titles keeps the chosen face. Japanese uses
  `line-break: strict`; Korean headings `word-break: keep-all`.
- Weights 400/500/600/700; tabular numerals for all times and readouts.

### 2.3 Motion

| Token | Value | Use |
|---|---|---|
| `--dur-micro` | 120 ms | hover, press, toggles |
| `--dur-reveal` | 80 ms | seek reveal |
| `--dur-state` | 180 ms | selection, tabs, expand |
| `--dur-view` | 240 ms | panes, drawers, overlays |
| `--dur-mood` | 1200 ms | colour glides on track change, in 36 steps (30 a second): the colour tokens are inherited from the root, so each change restyles the page, and a per-frame glide grew the renderer's heap on every track change |

Easings: `--ease-enter` (entrances, hover/state changes), `--ease-exit` (exits),
`--ease-in-out` (two-way glides); linear only for spins. `--rise` (3px, 0 under reduced
motion) is the entrance travel for content arriving in place: the page enter, `.arrive`,
the shelves, Now Playing's columns (× 1.2) and the player bar (× 0.4). It was 10px (and
the page enter 8px); the owner chose a fade with a 3px rise (2026-12-16), because a bigger
rise blurred page titles as they moved.

**Arrival rules (page changes).** Content enters once, when it is ready, in page order:
- Route enter: the page fades in with a `--rise` (3px) rise, over `--dur-state` (180 ms)
  with `--ease-enter`; none under reduced motion. While a view shows only its loading
  state (`.page > .loading:only-child`) the enter is held and plays when the content
  replaces it, so a spinner never rises in ahead of a page that then snaps in. A page
  with anything beside its spinner (a header) enters at mount instead.
- Explore holds its chips, "New to you" and TIDAL's rows until both its history-based
  parts and the explore rows settle (2.5 s cap), then they rise in together; the title
  and search field stay put.
- `Loading` appears only after 320 ms (then fades in): quick loads show no spinner.
- Startup: the window first shows once the page has loaded (`window::first_show_gate`,
  1.5 s fallback), with the native window and webview already in the saved look's `--bg`
  (`window::boot_background`), so it never opens blank. It opens on `index.html`'s boot
  screen (`#boot`, inline so it paints before the bundle): the app mark at once, and
  after the same 320 ms a spinning `--text-muted` arc around it (a fade only under
  reduced motion). `lib/bootScreen.ts` fades the screen out over 180 ms once
  `auth_restore` settles; WindowControls stay above it.
- Language switch (picker only, `lib/retype.ts`): every visible text the switch changed is
  erased back to the prefix it shares with the new text (220 ms), then typed in the new
  language (340 ms), all strings together whatever their length, so the layout settles
  in one go. Live regions, form fields and code are left alone; a text its owner rewrites
  mid-way (a clock) keeps that text. None under reduced motion; boot never animates.
- A page whose data is cached (`lib/viewCache.ts`; revisits, or a card or sidebar link
  hovered before the click) renders complete on its first frame and plays the same rise;
  a background refresh that changes something updates in place.
- Library lists under an already-risen header (Feed, Albums, Playlists, Mixes, Profiles)
  bring their content and header count in together with `.arrive` (app.css: `--rise`,
  `--dur-state`, the page enter's fade) when they had to load. A count's space is held while loading (no "0"
  flash). Re-sorting Playlists keeps the grid up and FLIP-glides the cards to their new
  places (320 ms) instead of swapping the grid for a spinner.
- Covers do not fade on load. WebView2 defers load events for lazy images, so a cover can
  paint before its `load` fires; a load-driven fade then hides a visible cover and fades
  it back in.
- Independently loaded shelves never insert above content already on screen. Artist
  reveals a section once it and every section above it have settled; Home holds its
  shelves and editorial rows until the personal sources settle (2.5 s cap), then they
  rise in with a 40 ms stagger. Each shelf rises by `--rise`. Each Home shelf sits in
  its own error boundary: revealed together, one throwing shelf would otherwise abort
  the whole reveal.
- Scroll: a new history entry starts at the top; back/forward restores the entry's
  offset once the page is tall enough, abandoned on user input or after 4 s
  (`lib/scrollMemory.ts`). Now Playing covers the routed page (kept mounted, hidden)
  rather than replacing it, so closing it reveals the page as it was.

Only `transform` and `opacity` animate (plus registered colour/number properties), with
two recorded exceptions (addendum `2026-10-15-oxitide-atmosphere-rules-addendum.md`):
hover/press washes (`background-color`, `color`, `border-color`) ease over `--dur-micro` —
the global `button` rule in `app.css` carries them, and track rows do the same — and the
docked queue's open/close glide (AR-5 as amended by AR-9). The rail animates its width
(380 ms, `--ease-in-out`). The page is held at its final width, and its single layout change
is FLIP-animated in step with the rail by `lib/queueTransition.ts`:
- positions travel, and cards with a visible box animate their width. So do clipping
  boxes whose content fits their width, such as a track table's scroller or a hero
  painted by absolute layers; their contents follow by layout. A carousel row that
  already overflows sideways is excluded, and its cards use the clipped-card fade.
- hidden or clipped elements leave a fading inert copy, and revealed ones fade in.

Any other layout animation needs a ruling.
Hover-expand panels (Settings → "Expand panels on hover", `ui.hover_panels`; not in Rack)
never reflow the page, and they stay open while a context menu opened from them is up
(`lib/hoverIntent.svelte.ts`). The collapsed rail opens after a 140 ms dwell and closes
260 ms after the pointer leaves; the rail itself widens over the page to
`--sidebar-expanded-width` (`--dur-state`, `--ease-enter`; 140 ms back on close), its
contents laid out at full width and clipped by the moving edge, and it stops at the player
bar. The closed queue arrives as the floating overlay (`queueFloat`, 320 ms here) when the
pointer rests 100 ms on the window's right 8 px, between the title bar and the player bar,
and leaves 280 ms after the pointer does. Shortcuts: `Ctrl+B` sidebar, `Q` queue.
Panel styles (Settings → "Player bar" / "Queue", `ui.player_bar_style` / `ui.queue_style`,
Docked default / Floating; Atmosphere and Instrument share them, Rack has its own shell).
Floating applies only above 760px; below it the docked bar and the modal queue overlay
return. Both floating panels are inset `--float-gap` (12px), rounded `--radius-sheet`, with
a 1px `--line` edge and `--shadow-panel`:
- the floating bar sits over the main grid track only (it follows the sidebar rail, a
  docked queue and Now Playing). It is 76px with a 60px cover, and `--player-height` (the
  bottom clearance in both styles) becomes 76px + the gap. The seek line runs round the
  card's top corners and tapers to nothing down each side (SeekBar's rim: top border
  only, a track at 35% `--text` (fainter and its thinned corner vanishes) and the accent fill, the fill clipped to the played
  share of the width). The card itself has no top border, so its `--line` sides thin out
  up into the corners where the rim's taper ends, at both ends alike. The
  hover wave covers only the straight edge and is tapered (`SeekBar` `taper`, `wave.ts`
  `WaveTaper`): it lies flat on the bar edge for 28px past each corner, then rises over
  32px. The rim's corners stay on hover (in the wave's `--text-muted`) and cross-fade into
  that flat stretch with staggered 6px fades, so the line runs unbroken from each corner
  into the wave at the same height. At rest it is fully
  transparent: squashed to `scaleY(0)`, its non-scaling stroke would otherwise leave a
  straight line on the edge that the docked bar's flat line hides but the rim does not.
  The sidebar and a docked queue run to the window bottom.
- the floating queue is a non-modal card: no backdrop, no page reflow (no glide), and name
  links leave it open. It stands clear of the caption band and of the player bar in either
  style, fills with `--surface-float`, keeps the width handle, and enters with
  `queueCard` (24px slide + fade, 240 ms; 320 ms for the hover peek, which also takes the
  card form).
`backdrop-filter` surfaces are a fixed set and never nest. On Linux (WebKitGTK,
`data-platform="linux"` from `index.html`) the card radio badge and the folder chip drop
their blur: WebKitGTK re-filters every backdrop on each composite, and Home's mix row held it
near 1 fps. Menus mark the selected
option with the accent, not a second background. A menu is clamped inside the window and
below the caption band (the caption buttons stay over everything); one taller than the
window scrolls, with the keyboard highlight kept in view.

Drag and drop (spec `2026-10-22-oxitide-drag-to-playlist-design.md`) has one look in every
mode, with no mode branches:
- **ghost:** a pill fixed under the pointer (offset 14/12 px), the context menu's glass
  (`--surface-float` with 8 % accent, `--glass-blur`). It shows one 34 px cover, or two
  stacked covers with an accent count badge, plus the label and a hint line: accent when a
  drop is accepted, `--text-muted` with the reason when refused. It scales in over
  `--dur-micro`, and appears at once under reduced motion.
- **targets:** a playlist row gets an inset 2 px accent ring on a 14 % accent wash; a grid
  card gets a 3 px accent ring around its cover. A refusing target dims to 55 % and the
  cursor becomes `no-drop`. While an add is running, a spinning disc (accent tick on
  `--line`) sits over the cover.
- **queue:** a 2 px accent insertion line between rows, with the current-track gaps closed
  while a drag is over the rail. A queue row's own reorder drag (its lifted row and dashed
  slot) turns into this ghost once the pointer leaves the rail sideways, and the row glides
  back to its slot. Dropped on a playlist it is added there; brought back over the rail it
  shows "Move here" and the insertion line, and moves the row instead of queueing a copy.
- **in-table reorder:** the existing table drop line.
- **confirm:** a drop of more than one track onto a playlist opens the playlist dialog's
  confirm step: a 16 px lead ("Add 20 tracks?"), a `--surface-2` card with small-caps
  From / To labels over the names, and a footer with an outlined Cancel and the accent
  "Add N tracks" button ("Adding…" while it runs).
- **duplicates:** a lead naming the playlist (accent), an "All" switch, and a scrolling list
  of rows (40 px cover, title, artist) each with a Keep one / Add both pill switch whose
  chosen half is accent-filled. The footer is "Skip duplicates" (outlined) and
  "Add N copies" (accent, disabled with none chosen).
- Long names in both wrap anywhere and clamp to two lines, with the full name on hover;
  track rows ellipsize.
- **selected track rows:** `--selection-bg` (13 % accent). A playing row keeps its stronger
  playing tint.

Save for Later and Collaborators (spec `2026-10-22-oxitide-save-for-later-collaborators-design.md`)
have one look in every mode, with no mode branches:
- **menu entry:** "Save for later" (`bookmark`) / "Remove from Save for later"
  (`bookmark-minus`), right after Favorite. The album, artist and mix headers carry a
  `DetailAction` ("Save" / "Saved", active when saved).
- **page:** Collection Albums' grid and insets. The type chips are 34 px pills
  (`--surface-1`, 1 px `--line`), and the chosen one is filled with `--accent` /
  `--on-accent`. Track cards carry a small uppercase "Track" tag (`--surface-3`) over the
  cover. Artists read from their round covers, playlists from their collages, and mixes
  from their usual mix tile (the Mixes & Radio chip comes after Playlists). A footnote
  counts saved videos, which are not shown.
- **Collaborators dialog:** the shared `Modal`. A full-width "Copy invitation link" row
  sits on a 40 px `--surface-3` circular icon well (a spinning accent tick while it
  works). Member rows have a 40 px round avatar (the picture, else initials on
  `--surface-3`), with "Owner" muted under the owner. A hairline footer holds the 7-day
  note and a text-button Reset link, whose confirm happens in place (Cancel / Reset link
  in `--danger`), with no second modal.
Ambient motion only while playing. `prefers-reduced-motion` is a hard floor in every
mode: ambient off, glides instant, slides become 120 ms fades. On Linux the loops that
run for as long as playback does (the discs, the now-playing mark, Rack's meters and
platter) draw at 30 fps through `lib/frameGate.ts`: WebKitGTK pays for every presented
frame in the app's main thread.

**Fixed volume (exclusive output).** While exclusive output plays at 100% and the device
sets the level (`volume_fixed`, spec `2026-11-05-oxitide-exclusive-fixed-volume-design.md`),
every volume control shows full and is locked, in every mode. The player-bar slider's
fill turns `--text-muted` at 50% opacity, without the hover glow. The mute button becomes
a disabled `lock` icon, with the hint "Volume fixed at 100% in exclusive mode; set the
level on your DAC or with the system volume" as tooltip and label. The Rack knob and the
phone remote follow their own sections. Turning on a fixed volume while the slider is
below 100%, in Settings or in the player bar's quality menu (2.1), opens `VolumeWarning`:
a non-destructive `ConfirmDialog` (accent confirm "Use exclusive mode") with a "Don't
show again" checkbox (`optOutLabel`).

### 2.4 Accessibility floors (all modes)

- Text ≥ 4.5:1; large text and UI glyphs ≥ 3:1.
- Focus-visible ring: 2px accent, 2px offset, keyboard only.
- Hit targets ≥ 24px (list rows keep full-row targets).
- Every custom control is a native button/input or carries the full ARIA pattern
  (slider: value text + keys; tabs: roving + panels; menus: active descendant).
- Decorative motion and meters are `aria-hidden`; their information is available as text.
- `document.title` follows the route; a skip link reaches `#main`.
- Clickable names (track → album, album, artist) use `NameLink` / `ArtistLinks`: they keep
  the surrounding text's colour and weight, underline on hover (muted list cells also lift
  to `--text`), and carry the name as a tooltip. They are `role="link"` spans so ellipsis
  still truncates them. In rows they take no Tab stop; the track menu's "Go to" items are
  the keyboard path. Names for the current page stay plain text. Inside rows that are
  themselves play buttons (queue, History) names are pointer-only nested links and the
  row menu carries the "Go to" items (spec `2026-10-15-oxitide-name-links-design.md`).
- **Windows contrast themes** (`forced-colors: active`; v1.1 A-3). The browser repaints
  text, surfaces, borders and outlines in the theme's system colours and drops gradients and
  shadows; `styles/forced-colors.css` (loaded last) maps the semantic tokens to system
  colours (`--accent` → `Highlight`, `--on-accent` → `HighlightText`, `--line` → `GrayText`,
  text and muted text → `CanvasText`, surfaces and veils → `Canvas`) with `!important`, so
  every mode, theme and Rack resolve alike. Rules:
  - Marks that carry state and are painted as fills (the seek, `Slider`, `VolumeSlider`,
    `Toggle`, `NowPlayingMark`, drop lines, the sort-rank badge) set `forced-color-adjust:
    none` on the smallest element and draw from those tokens or system colours directly:
    played/on/level in `Highlight`, unplayed track framed in `CanvasText` or `GrayText`,
    knobs and thumbs `ButtonText`, disabled `GrayText`. The seek's thumb shows at rest.
  - State shown by a tint (selected and current rows, the open sidebar page and playlist,
    Settings and Now Playing tabs, a playing card, drop targets, Rack's lit keys) becomes a
    `Highlight` outline drawn inside the box (`outline-offset: -1px`/`-2px`); the chosen
    `Segmented` segment and `Select`/`SortSelect` option take `Highlight` / `HighlightText`.
  - Focus rings are `Highlight` outlines. Icons are `currentColor`, so they follow the
    forced text colour.
  - Decorative layers go: the cover `Backdrop`, grain, glass blur, dynamic-colour washes,
    cover tints, the disc's sheen. Rack stays usable without its skin (grain and lamp glows
    off; lamp `Highlight`, display ink `CanvasText`).
  - Components never branch on the mode here either; each widget keeps its own
    `@media (forced-colors: active)` block next to the rule it adjusts.
- **Track-change announcements** (A-4): a polite, atomic live region (`TrackAnnouncer`,
  `lib/announce.svelte.ts`) says "Now playing: {title} by {artists}" when the user starts or
  skips a track (play from a list, next, previous, a queue jump). The desktop `api` marks
  those commands (`lib/trackIntent.ts`); the engine's next `now_playing` takes the mark, so
  automatic advances, the phone remote and media keys stay silent. The text clears after 7 s.
- **Interface zoom** (A-5): Settings → Appearance → Language & text → Zoom, 80–150 % in
  steps of 10, and Ctrl+= / Ctrl+− / Ctrl+0 (also on the sign-in screen and while typing).
  It is the webview's own zoom (`set_zoom`, `[ui] zoom`), so CSS pixels and every container
  or media query scale with it; layouts must hold at 150 % at the minimum window size. The
  mini player always runs at 100 %.
- **Keyboard shortcuts** (Settings → System, UP-D2): one row per in-app action, each with two
  keycap buttons, a main key and a second one. A key reads as a keycap (12.5px 600 on
  `--surface-2`, a 1px `--line` border with a 2px bottom edge, 6px radius, as the global hotkeys'
  `kbd`); hover and focus take `--surface-3`. An empty slot is a dashed, transparent keycap in
  `--text-muted` reading "Not set" (main) or "Add" (second). Clicking one records in place: it reads
  "Press keys…" with an `--accent` border and text (a Highlight outline in forced colours);
  Backspace or Delete clears it and Esc cancels. Esc and the zoom keys stay a read-only list under
  the rows, and *Reset to defaults* (`undo-2`, disabled while nothing changed) ends the card; it
  asks first in a `ConfirmDialog` (danger confirm, also "Reset to defaults"). A key another action
  has asks with the hotkeys' reassign dialog; a key that edits text, moves focus, is fixed, or is a
  global hotkey is refused with an error toast. The global hotkeys refuse the same text-editing and
  fixed keys (a global zoom key would take zoom from every app), and a keyboard shortcut's key (the
  global one would catch it first and end the shortcut).

### 2.5 Performance (PM-D1)

Every visual change states its cost and re-runs the affected Track 3 scenarios under
unchanged `scripts/perf/budgets.json`. Instrument is the performance baseline. A mode
that is not active must cost nothing.

### 2.6 Fixed volume (ASIO, all modes)

ASIO has no endpoint volume, so any level below 100% would be software scaling and break
bit-perfect output; on an ASIO device the engine holds volume at 100% (`volume_fixed`) and
the DAC's own control sets the level. Every volume control reads full and takes no input,
with the shared `FIXED_VOLUME_HINT` (`lib/volume.ts`) as its title / value text: the
player-bar and mini `VolumeSlider` dims to 55% with its range and mute button `disabled`
(`not-allowed`, hover glows off); Rack's knob is in rack `DESIGN.md` §5.7, the phone in §4.

### 2.7 Local library (V2 M4)

The Local library (V2-D41) adds these elements. Each reads the semantic tokens above, and none
branches on mode.

- **Source state chip** (Settings → Sources; the sidebar's sources show a marker slot instead, §2.17).
  The chip (`SourceStateChip`, V2 M4 T33) is a 20px pill on a 1px `--line` border over `--surface-2`, 11.5px
  600 `--text-muted`, not uppercase. Its 6px dot takes the state's colour: `--success` when ready,
  `--warning` for a drive not connected, offline, signed out or needs setup, `--danger` for an
  error, `--text-muted` when off. Its label follows. While the source works, the work follows in
  500 weight with tabular numerals, short ("Scanning 42%", "Finding files…" while the scan's total
  is not known, "Analysing 25%"). A ready source at work drops its "Ready" label. The work takes
  one of two looks, from `appearance.scanRing` (the owner, 2026-12-05):
  - **Tide** (Atmosphere, Studio): the pill fills like water, `--accent` at 24% from the left to
    the progress, its leading edge a small lapping wave (stepped, 2.4 s). The rim turns
    `--accent` at 35% over `--line` and the text `--text`. A ready source drops its dot too. While
    the size is unknown a band of water sweeps across; under reduced motion the water stands
    still. In forced colours the water is a 2px `Highlight` line along the bottom.
  - **Ring** (Rack): the dot becomes a 12px progress ring (2px `--line` groove, `--accent` arc,
    the lamp colour there) and the text is the bare percentage ("42%"); the sentence stays the
    accessible name. Unknown size turns a 30% arc (stepped, still under reduced motion).

  The chip shows for every state, Ready included.
- **Scan progress** (Settings → Local, under the folder buttons): while a scan runs, a full-width
  4px `ProgressBar` with a 12.5px `--text-muted` line under it carrying the counts ("Scanning 250
  of 1,000 files"; "Finding files… 12 read so far" while the total is not known).
- **Format line** (quality badge, plate, Info panel): a local track's format is the neutral line
  (V2-D18): `FLAC · 96 kHz · 24-bit` for lossless, `AAC · 256 kbps` for lossy. In a track table's
  quality column (UP-D3) every source shows the same readout, 600 weight, tabular figures, never
  upper-cased by CSS ("kHz" keeps its case), with no tag around it. The numbers take one step
  under the row's text (`--font-body-size` − 1px: 13px, or 12px in compact density) and the tier
  words stay an 11px, 0.02em-tracked tag. With numbers the column is 148px wide, and they sit in
  two slots: the rate (a `min-width: 8.5ch` slot, flush right) then the depth (`6ch`,
  flush left), so the rates and depths line up down the list (`44.1 kHz  16-bit` over
  `192 kHz  24-bit`). Every readout is one width, centred in the column under its centred
  heading (`sortHead`'s `center`), which keeps them in line. A lossy
  file's bitrate sits in the rate slot (`320 kbps`). The whole line with its tier or codec is the
  tooltip (`MAX · 96 kHz · 24-bit`, `FLAC · 96 kHz · 24-bit`). Lossless and Max (a local file past
  16-bit or 48 kHz counts as Max) take `--quality-tier` (the cover's tertiary colour); anything
  lower stays `--text-muted`. A local file always shows its numbers. A TIDAL row shows its tier
  word in compact mode (`LOSSLESS` coloured, `MAX` coloured with a 1px outline of its colour; the
  others keep a transparent outline's room so the words start level, `AAC` muted). In detailed
  mode it shows the numbers only, the tier words staying on the player bar, Now Playing and
  Settings: the real ones once the track has played at that tier, else the tier's standard
  (`44.1 kHz  16-bit`; Max's rate varies, so its slot stays empty: `24-bit`). A tier with no
  numbers (AAC) and a file with none ("Format unknown") keep their word. In a table narrower than
  1180px (a container query) the readout takes its short form: `24/96`, `320 kbps`, `24-bit`. The player bar's plate shows it in place of the
  TIDAL tier, and so do the Now Playing badge and the Rack's amp, deck, mini and info Quality row (the
  deck's silk and display annotation lose their TIDAL legend, and the signal path's first lamp reads
  Local). A local file's quality menu offers no streaming tiers. The phone's now-playing badge shows
  it too. A TIDAL row keeps its tier badge (MAX, LOSSLESS, AAC) in its uppercase style.
- **Local Info panel** (`LocalInfoPanel.svelte`, in the track info modal): the facts list of the
  TIDAL Info panel, with the same 88px label column and 10.5px uppercase `--text-muted` labels, in
  this order: Path (`--text`, wraps anywhere), Drive (its name, the USB or This PC badge, then
  "Connected" in `--text-muted` or "Not connected" in `--warning`), Quality (the format line),
  Bitrate (when known), Size, Duration and Copies. Under a 1px `--line` rule sits a *Show in folder*
  `tool-btn` with the folder icon. While the drive is away the button is disabled and its reason sits
  under it in `--text-muted`, and the Path reads "—". The panel asks the source on each open.
- **Show in folder** (track menu): the item after Track info, with the folder icon. While the drive
  is away it is disabled, and its reason is the item's second, muted line.
- **Set-up entry** (sidebar): while Local has no folder, its group is one nav item, the hard-drive
  icon and "Set up Local". It is styled as any nav item (muted text, the accent tint when current).
- **Unavailable track row**: the row dims to 45% opacity (its title and cells), like a blocked row.
  Its title cell carries a 1px `--line` outline pill, 11px `--text-muted`: "Unavailable". The row
  cannot play, and play-all and play-folder skip it.
- **Folder row** (folder browser): one row of at least 40px, the folder icon and the name in
  `--text-muted`. Hover and focus take `--surface-2` and `--text`, as a menu row does. Subfolders sit
  above the track table; beside one they scroll on their own past 40% of the view. A folder's head is
  the Tracks page's: Shuffle, Play, then *Add to queue*, the 32px round outline buttons. A folder
  with tracks fills the view (the table scrolls); one with only subfolders is a plain scrolling page.
- **The Local pages match TIDAL's** (each element is the TIDAL page's own, not a look-alike):
  - *Artists* is TIDAL's Artists page (see Profiles above): by name (its default) the index with its
    panel (`ArtistIndex`), by Date added (newest first by the day an artist's first track arrived;
    the library sorts it) the grid of `ArtistRecord`s.
  - *Albums* and *Artists* hold the count's line while loading (hidden, so the header never moves) and
    the grid rises in (`.arrive`). Each has TIDAL's filter box (`.search-input.page-filter`, the same
    folding: "beyonce" finds Beyoncé), over every album or artist (the rest load first, as the Tracks
    table's filter does), and TIDAL's "No … match" line. *Artists* in name order loads every artist
    first too: the index's sections and the jump's counts need them all.
  - *A Local album* has TIDAL's stats line (the year when tagged, the track count, the length), the
    *Add* (`list-plus`) action, and one "Volume N" section per disc of a multi-disc album.
  - *A Local artist* is a scrolling page (as TIDAL's) under TIDAL's `ArtistHero`: the portrait,
    its blurred backdrop and palette tint, the big name, Play, Shuffle and the heart, and *Artist mix*
    among its actions. With no TIDAL profile there is no bio, links, fan or listener count; the
    album count takes the counts' place. Its *Albums* and *Tracks* sections sit under the app's `h3` with TIDAL's
    shelf spacing (28px) and rise.
  - *A Local mix* and *a folder* fill the view with their track table, as TIDAL's mix does.
  - *Folders* (UP plan T5) shows the library folders as cards in a grid that wraps at 340px: an
    88px cover on `--surface-2`: its four most used images two by two, edge to edge (as an
    artist's collage), or with fewer the image on most of its files, or the `hard-drive` mark,
    the name at 16px 600, "743 tracks · 52:35:28" and the path in `--text-muted`, and pill tags for
    the drive (USB drive / This PC) and, in `--warning`, *Not connected* (the card at 70%). A
    folder's page has a 13px path line above its title (*Folders* › each folder above, links that
    underline on hover). Its subfolders are 52px rows: a 40px cover or the `folder` mark, the name
    in `--text` with its counts under it, and an *Album* pill (`disc-3`) when the whole folder is
    one album. The page has the other Local pages' 24px side padding.
- **Local list toolbar**: the page title over the count in `--text` at 62%, then the filter with its
  genres (§2.13a), then the sort select (the shared `SortSelect`). The artists page lists everyone, the artists
  credited only on tracks included.
- **Empty state**: the shared `EmptyState`. Its action is the set-up entry while no folder is set up.
- **Search scope for Local**: the same switch and blocks as TIDAL's (§2.1). Local's state lines read
  "Drive not connected" (unavailable), "Local is not set up yet." with *Set up Local* (needs setup), or
  "Needs attention" with the detail (error). A library still opening fails with its message and *Retry*,
  never a spinner. Album and artist results are the Local cards, and open the Local pages.

### 2.8 Source gate, onboarding and notices (V2 M4)

What shows at start is the start gate's answer: onboarding, the full-screen TIDAL login (TIDAL
the only source in use), or the app. Onboarding and the login are full-screen pages with no
shell around them. Nothing here branches on mode; every surface reads the semantic tokens.

- **Choice cards** (`.choice` in `views/Onboarding.svelte`): one label per source with its
  name, a line on what it needs, and a `Toggle`. A card is `--surface-2` on a `--line` border
  with `--radius-card`. The on card takes the selected-row look of the output device list: a
  45% accent border over a 7% accent wash.
- **Folder rows** (`lib/components/LocalFolderList.svelte`): a `--surface-2` row on a `--line`
  border with `--radius-control`, a folder icon in `--text-muted`, the volume label (the path
  beneath it when both are known), and a badge.
- **Badges** (`.badge`): "USB drive" or "This PC" as a `--surface-3` pill with 12px `--text-muted`
  text at weight 600. A folder whose drive is unknown shows no badge.
- **Step buttons**: Back and Skip are `--surface-2` buttons on a `--line` border. The step's
  forward button (Continue, Start, Done) is the `--accent` fill with `--on-accent` text. Start
  is off until a folder is listed; the others are off while busy.
- **Inline sign-in** (`lib/components/TidalSignInPanel.svelte`): where TIDAL's pages would show
  with TIDAL signed out and another source on, a `.lit` panel holds the title, one line of text
  and the sign-in controls. It is 440px at most, with a 48px gap above it.
- **Notice area** (`lib/components/NoticeArea.svelte`): one quiet strip at the top of the window,
  centred, 560px at most, `position: fixed`, so a notice never moves a page's height. Each notice
  is the toasts' glass, so the page behind it never shows through sharply: `--surface-3` under the
  `--edge-lit` rim, `blur(var(--glass-blur))`, with `--shadow-panel`. Its tone is on the icon
  alone: `--accent` for information, `--warning` for a problem. Its links are `--accent` text,
  underlined, and its dismiss button is a 24px icon button. It is hidden in the mini player and
  during onboarding and the login.
- **First-run notice** (V2 M7, M7-D7; `lib/migrationNotice.svelte.ts`): the release build's one-time
  word on the 1.x data is the first row of the notice area, in the same row style (information
  tone, or warning when the move failed). It says what came over in everyday words, and *Open
  backups* leads to Settings → Storage, where *Earlier OxiTide data* lists the 1.x copy; it shows no
  path. Good news goes away by itself after 8 seconds (a 240ms fade up by 8px, none with reduced
  motion), for good. The time counts only while the notice can be read: not under a dialog (Welcome
  opens over it at the same start), not in a hidden window, and not while it is pointed at or holds
  the focus. *Open backups* ends it too. Bad news, a failed move or files that could not be read,
  stays until it is closed.

### 2.9 Sources and backups (V2 M4, T30)

Settings opens on its first tab, Sources (V2-D38). Each source is a card, and the library backups
are a Storage section. Nothing here branches on mode; each element reads the semantic tokens.

- **Source state chip** (`lib/components/SourceStateChip.svelte`, shared with T33's sidebar): a
  pill of 12px `--text` at weight 600, 2px by 9px padding, a 999px radius, a 1px border at 40% of
  its tone over a 10% wash, and a 6px dot in the tone. The tones: ready `--success`; needs setup
  `--accent`; unavailable and offline `--warning`; needs attention `--danger`; signed out and off
  `--text-muted`. A source's background work (a scan's percentage, indexing) follows the state, set off
  by a 1px hairline at 40% of the tone, in 500 weight `--text-muted`. In forced colours the chip is a
  `Canvas` pill with a `CanvasText` outline.
- **Source cards** stack, each the page's full width (side by side, a short TIDAL card sat beside a
  long Local one over a column of empty space).
- **Source card** (`settings/SourceCard.svelte`): a settings card with the section recipe
  (`--surface-1`, a `--line` border, `--radius-card`). Its header strip, at the header's right
  edge, holds what every source has, in one line with 10px gaps: the state chip, the default marker
  (or *Make default*, a compact `Button`), the order arrows and the on/off `Toggle` (named "Use
  TIDAL", "Use Local"). The header wraps (`SettingsSection`): below a 220px title the strip takes a
  line of its own, right-aligned. A line of 12.5px `--text-muted` heads the body when the switch
  needs words: why the last source on cannot be turned off, or, for a source that is off, that its
  favorites and playlist entries stay. The source's rows follow, then *Remove source* for every
  source but TIDAL (UP-D6: its switch and Log out cover it), off with the same reason on the last
  source on.
- **Default marker**: "Default" as a pill (12px, weight 600, `--accent` on a 14% accent wash, 3px by
  10px, 999px radius) on the source that opens at start; its tooltip says what it means. A source
  that is off has neither marker nor button.
- **Order arrows**: two 15px icon buttons (`.tool-btn compact`), 4px apart. At either end an arrow
  dims to 40% opacity and stays focusable (`aria-disabled`), so the focus is kept after a move.
- **Local's groups** (`LocalSourceBody`): Library (the music folders, Tag health), Artwork,
  Analysis and Mixes, each under a heading of 11.5px weight 650 `--text-muted` capitals (0.06em
  tracking, 14px by 18px padding over 4px) with a `--line` hairline above it. Artwork and Analysis
  fold (`<details>`, closed at first): the whole heading line toggles, with a 14px chevron, turns
  `--text` on hover, and while closed carries a one-line summary on its right in 12.5px tabular
  sentence case ("1 of 3 on"; "743 of 743 analysed · 7 failed", or "Off"). The settings search opens
  a folded group to reach its row.
- **Account row** (TIDAL): signed in, its help line names the profile ("Signed in as Zeph. Logging
  out keeps your settings."), read from the page cache the Profiles page shares; the plain line
  until it loads.
- **Folder rows, detailed** (`LocalFolderList` with `detailed`): the folder row of §2.8, with the
  track count in 12px `--text-muted` and tabular figures. A folder whose drive is away shows a "Not
  connected" badge in `--warning` on the `--surface-3` pill, and its name in `--text-muted`.
- **The drive switch** (V2 M6 T51): a folder on a connected external disk that does not say it is an
  SSD (USB or FireWire, seeking or silent about it) gets a second line inside its row, under a `--line`
  rule and lined up with the folder's name: the shared `Toggle`, then "Analyse while music plays from
  this drive" (13px `--text`) over one sentence of why in 12px `--text-muted` ("This drive doesn't say
  it's an SSD, so the analysis waits while music plays from it. Turn this on if it is one."). The whole
  line is the switch's label; its accessible name carries the folder's name. The mark belongs to the
  drive, so toggling it on one folder flips every folder on that drive at once, and a refusal flips them
  back. No switch for an SSD that says so, a card or stick, an internal, network or unknown drive, or a
  drive that is away (its mark is kept). Rows without the switch keep their one-line shape. Onboarding's
  list never shows it.
- **Backups** (`settings/Backups.svelte`, `EarlierData.svelte`, both over `BackupRow.svelte`; spec
  `2026-12-19-oxitide-backups-and-going-back-design.md`): a row is a 30px icon square, a weight 600 line
  that says what the backup is, a 12.5px `--text-muted` line of facts, then a lock, one button and the
  menu. The icon says the kind and is never a trash can: `calendar-clock` for a daily one on
  `--surface-2`, `bookmark` (before a change) and `save` (made by you) on an accent 14% square. The
  first row is `--success` with a check, or `--warning` while a problem stands. Rows have no rules
  between them; `--line` separates the first row from the list. A lock's reason is its label, its
  tooltip and a line of its own in the menu, at full strength under the disabled *Delete…*. The text
  the info button opens is a `--surface-float` bubble over the list.
- **Restore dialog** (`settings/RestoreDialog.svelte`): the form `Modal` at 560px, one part per row with
  `--line` between rows and no box around them. A part that would change something has a native check
  box; the others have a dash there and a muted title. *Put everything back…* sits behind *More
  options…* under a `--line`, and turns the same dialog into its confirmation: what goes with a
  `--danger` cross, what comes back with a `--success` arrow. While it works its buttons are off and
  Escape does nothing. A backup taken before a deletion opens on that playlist alone, and *Restore
  something else from this backup* is the neutral `Button` under its text, with a `chevron-down` after it
  in place of an ellipsis (owner, 2026-12-23: as plain text it did not look like a button; it opens a list).
- **Recently deleted** (`views/DeletedPlaylists.svelte`): 44px covers, a weight 600 name over the dates.
  Its row in the sidebar is quieter than a playlist (13px, `--text-muted`, the icon where the covers
  are) and is there only while something is in it.
- **Mark a problem** (preview builds only; `MarkProblemDialog.svelte`, plan
  `2026-11-30-v2-preview-field-log.md`): the shared `Modal`. A `--text-muted` line says the moment
  is already marked, then a three-row textarea (`--surface-2`, 1px `--line`, `--radius-control`)
  for the optional note. *Close* is the neutral button and *Save* the accent one (the
  `ConfirmDialog` pair); both end with a "Problem marked" success toast. Settings →
  Troubleshooting shows a *Field log* row with a *Mark a problem* button (`alert-triangle`) only
  while the field log runs; release builds never show either.

### 2.10 OxiTide playlists (V2 M5, T35)

OxiTide's own playlists (V2-D21) hold tracks from any source. They have a section of their own
in the sidebar, a page, and a place in the add-to-playlist picker. Nothing here branches on
mode; every element reads the semantic tokens.

- **Sidebar section** (`Sidebar.svelte`): a section among the sources (2026-12-17, §2.17): first
  by default, under the rule that holds Arrange sidebar's pencil, and anywhere above, between or
  below the sources once moved in Arrange, with a `--line` rule on each side that faces a source.
  The heading is the
  playlist heading of the TIDAL tree (`--text-muted`, 12.5px, uppercase) reading "OxiTide
  playlists", with a 24px `+` icon button at its right. Each playlist is the TIDAL tree's playlist
  row (2026-12-17, owner; `TreeRow.svelte`, which both lists use): 7px padding on every side
  (2026-12-18, owner: 5px over and under but 9px beside it, the cover read as touching the row's
  top and bottom), no gap between rows, a cover of `--thumb-size` + 14px (6px radius), then the
  name in 14.5px 550 `--text` (ellipsis) over its size (`common.trackCount`, 12px `--text-muted`
  at 80%, tabular). The cover is `OxitidePlaylistCover` from the list's own `covers` (up to four
  different covers from the first 40 entries, read with the list): a 2×2 mosaic with four, else
  the first whole, else the blank tile of an empty TIDAL playlist.
  - **Depth** (2026-12-18, §2.19): a cover with art is seated on the surface, with the raised key's
    light (`--shadow-raised`: a lit top edge and rim over the art, a contact and a soft drop shadow
    under it), drawn by a layer over the art. A cover without art (`Cover`'s fallback) is a well
    instead: `--surface-sunken` with `--shadow-sunken`. A folder's icon has neither. Rows stay
    flat; the open one keeps its tint, with no plate (the plate means chosen).
  - **The end of a row:** a pinned row ends in a 14px `pin` in `--text-muted` at 80%, centred on
    the two lines, shown only while the pointer is on the row or it has the keyboard focus
    (2026-12-18, a `--dur-micro` fade); its place is kept while hidden, so the name never shifts.
    Unpinned rows have nothing there, so the name keeps the width.
  - The open playlist takes the tree's 12% accent tint; the playlist played from takes the
    `--accent` label and the record at the row's end, 8px after the pin (2026-12-18, owner: the
    right side was empty, and the record no longer covers the art). Only its left half shows
    (2026-12-19, owner): its centre sits on the row's edge (the box reaches through the row's
    7px padding and clips the rest), and it fades out toward that edge with a mask gradient, the
    way a card cut at Home's carousel edge does, so it reads as a record going past the edge.
    `SidebarRecord.svelte` draws it. Settings → Covers & records picks it in one *Sidebar
    record* row, one setting for every mode: a picture instead of help text (owner, 2026-12-19), a
    sunken well holding one playing, open row (an accent-wash cover, bars in place of the name and
    the track count, so there is no sample text) with the record as chosen, turning while
    playback runs; beside it (under it when narrow) *Size*, Large (default: the cover's height,
    `--tree-thumb`, so it follows the density) or Medium (30px), and *Fade*, Long (default: the
    whole visible half fades) or Medium (its first 35% stays solid). On the rail it stays whole
    over the cover at 16px on a 55% `--bg` scrim, and an add in flight keeps its spinning disc
    over the cover.
  - Rows are 58px (54px from 2026-12-17 to 2026-12-18; 34px before). With none made, a line in
  `--text-muted` says so. The section shows with TIDAL off or signed out, because it depends on no source. The
  collapsed rail shows one `list-music` icon (tooltip "OxiTide playlists"), which opens a menu of
  the playlists (pinned first, with the `pin` icon) and *New playlist…*; the icon takes the accent
  tint while a playlist is open.
- **The line and pins** (SB-D11, 2026-12-16): pinned playlists list first, then the rest by last
  change, and the first five (the line's number, never fewer than the pins) show. Under them,
  *Show more / Show less* as under TIDAL's tree (12.5px 500 `--text-muted`, its label at 40px, a
  16px chevron), with the hidden count in 12px at 80% tabular figures while
  collapsed. The playlist played from, and the one open, stay listed in place past the line. A
  drag resting on Show more shows a closed source's spring: the drop ring and wash, and in
  Atmosphere the 20% accent sweep over 600 ms, then it opens. A row's right-click menu holds
  *Open*, *Pin to top* / *Unpin* (`pin` / `pin-off`), a divider and *Arrange sidebar*; the
  playlist page's "…" menu has the same pin item, first.
- **Drop target** (a sidebar row): the TIDAL tree's recipe: a 14% accent wash with a 2px inset
  `--accent` ring while a drag that would be added is over it, 55% opacity for a refusal (rows
  dragged back from this playlist), `aria-busy` while an add runs, and a `Highlight` outline in
  forced colours. A row is also a drag source: the playlist itself.
- **Playlist page** (`views/OxitidePlaylist.svelte`): the shared `DetailHeader` (kicker
  "Playlist", the name, the description as its subtitle, a stats line "12 tracks · 48:10 ·
  Unavailable: 2" (one message; the length is a clock time, shown once the whole list has
  loaded) in 62% text, Play, Shuffle, the track search, *Edit* and *More*) over the shared
  track table (`kind="oxitide-playlist"`: no quality, popularity or release columns, since a row
  is a snapshot). The cover is `OxitidePlaylistCover`: four different covers in a 2×2 mosaic with
  no gap, else the first cover whole, else the cover fallback. An empty playlist shows the shared
  `EmptyState` line in `--text-muted` under the header.
- **Unavailable row**: the row of §2.7: 45% opacity and the "Unavailable" pill. It is a snapshot
  whose source is off, or whose track the source no longer lists; it stays in place, cannot play,
  and every play path skips it. The summary line counts them. Rows show at once from their
  snapshots; the dimming arrives when the sources have answered, with no spinner.
- **Reorder** (one row or a selection): the table's in-place drag, with its 2px accent drop line
  between rows. A drag of a selection keeps the rows' order among themselves. Nothing moves on
  screen until the backend has answered; then the list is swapped in whole (no blank, no jump to
  the top).
- **Delete**: *More → Delete playlist* opens the shared `ConfirmDialog` (danger button). Its text
  says OxiTide takes a backup first and where to restore it (Settings → Storage).
- **Picker** (`PlaylistPicker.svelte`): the list step has *New playlist…* first (an OxiTide one),
  a quiet group label "OxiTide playlists" (11.5px, uppercase, 0.08em, `--text-muted`) over the
  playlists with their counts, then, only for a TIDAL track and only while TIDAL is on, the group
  "TIDAL playlists" with *New TIDAL playlist…* and TIDAL's list (its own loading and error line).
  A row's counts are 13px `--text-muted`. Tracks no TIDAL playlist can take are named in a 13px
  `--text-muted` line in that group; with none a TIDAL playlist can take, the line stands alone.
  The OxiTide create step is the name and description of the TIDAL one, without the cover and the
  public switch. "Save queue as playlist" opens it with the queue's track count above the name.
- **Queue panel**: *Save queue as playlist* is a third 16px icon button (`list-plus`) in the
  header's tool group, between the current-track and clear buttons; it is off while the queue is
  empty.

### 2.11 The tag editor (V2 M5, T38)

*Edit tags…* opens one modal (`TagEditor.svelte`, on the shared `Modal`, mounted once in `App`) for
a local track, a local album or a selection of local rows. It rewrites the audio files themselves,
so it says what it will change and what it did, in the semantic tokens and the shared controls; no
mode changes it.

- **Entry points**: the row menu and the player's local-file menu (a `pencil` item right after
  *Show in folder*), the menu of a selection of local rows (one *Edit tags…* before *Remove*), and a
  *Edit* action (`pencil`) in a local album's header, whose tooltip reads "Edit album tags…". A TIDAL
  row never offers it, and a selection that has a TIDAL row does not either.
- **Layout** (polished 2026-12-05): the shared `Modal` in its `form` layout, 760px (94vw at most,
  88vh tall). The title stays at the top and a footer at the bottom (a `--line` rule above it: the
  job's status line on the left, Cancel and Save on the right); only the form between them scrolls,
  and nothing is ever wider than the panel. A 168px column on the left holds the cover; the fields
  sit in two columns beside it: Title, Artists and Genres across both, then Album | Album artist,
  Track number | Disc number (each: number, "of", total, centred tabular figures), Year or date |
  Composer, then Compilation and Comment across both. Below 600px of form width the cover sits
  beside its buttons above the fields; below 420px the fields are one column (container queries).
  Labels are 12px 500-weight `--text-muted`; a field that was touched turns its label `--accent`.
  Inputs are 14px in the field well (§2.19; 2026-12-18, owner: they were `--surface-2` boxes with a
  `--line` border): its `--surface-1` hover wash and its 1.5px accent ring on focus. A field with a
  problem takes a `--danger` border round the well and a 12px `--danger` line under it. The footer is the shared `DialogFooter` with the shared
  `Button`s (Cancel secondary, Save primary: the `.tool-btn` recipe every other button uses, which
  Rack skins as a key); the cover buttons are quiet rows that take `--surface-2` on hover.
- **Several files**: a field they share shows its value; one they differ on is empty with the
  placeholder "Multiple values" and stays out of the change until it is typed in. Title is hidden
  (one title for many files would be a mistake). The Compilation checkbox is in the in-between state
  when they differ. *Number in order* (a quiet 12px `list-music` text button under the track number)
  numbers the list 1 to n, per disc when the files have several, and turns the track boxes into the
  placeholder "Numbered in order"; typing in either box turns it off. A collapsible "Files: N" list
  names every file; a file the editor cannot write (a `meta:` identity, WAV, AIFF, Opus…) is dimmed
  with its reason and left out of the job, and the list opens by itself when one is there.
- **Cover panel**: a 160px square on `--surface-2` showing the cover the files share (drawn from the
  file's own picture), the picked image, or an `image` icon; a 12px `--text-muted` line says what it
  is ("Embedded cover, 412 kB", "The covers differ", "New cover: PNG, 1.2 MB", "The cover will be
  removed"). Under it, small text buttons with 14px icons: *Replace…*, *Use folder image*, *Remove*,
  and *Undo* once one was chosen. With several files they act on all of them. An image over 2 MB adds
  a plain 12px line that it is embedded as it is and never resized; it is a warning, not a refusal.
- **Chips**: a name is a 13px pill on `--surface-3` with a 12px `x`; Enter or a comma adds the typed
  name, Backspace in the empty box removes the last. A semicolon in a name is refused (it separates
  several names in some tag formats).
- **Saving**: Save is off until something changed and the form has no problem. While the job runs the
  fields are disabled, Cancel is off, Escape and the outside press do nothing (closing mid-job is not
  offered), and a 12px line reads "Saving 3 of 12…", or "Waiting for the library scan to finish…" while
  a scan holds the job back.
- **Report**: a 600-weight line ("Everything saved (12)" or "Saved: 11. Not saved: 1.") over the files
  that failed, each with its own 12px `--text-muted` reason in words ("Another program is using this
  file. Close it, then retry."). *Retry the failed files* runs only those with the same change.
  A file whose replacement lost the original gets *Restore* (an `undo-2` text button) beside its line;
  a refusal of it (a file took the name meanwhile) shows under the file in `--danger`. *Close* ends
  it; the library views behind it read their data again.

### 2.12 M3U8 import and export (V2 M5, T36)

A playlist moves in and out as an M3U8 file (V2-D22). The files are chosen in the OS's own *Open* and
*Save as* dialogs, so OxiTide draws only the entry points, one toast and one report. Nothing here
branches on mode; everything reads the semantic tokens.

- **Entry points**: a 24px `download` icon button ("Import playlist…") in the OxiTide playlists head,
  right of the `+` button, off while a transfer runs; in the collapsed rail it is the last item of the
  playlists menu, after *New playlist…*. *Export as M3U8…* (`upload` icon) is the first item of a
  playlist page's *More* menu, above a divider and *Delete playlist*. The Hi-Fi Rack shell has no
  sidebar, so it has no import button (its playlist page's menu has the export).
- **Toasts**: an import with nothing missed says "Imported “Road trip”. Tracks added: 12" as a success
  toast and opens the new playlist's page. An export says "Saved Road trip.m3u8. Entries without a
  file, written as comments: 2": it names the file, never its folder. A refusal (a file over 10 MB or
  20,000 entries, a backup that could not be taken, a folder that cannot be written) is an error toast
  with the backend's text. A cancelled dialog says nothing.
- **Report dialog** (`M3u8Report.svelte`, on the shared `Modal`, mounted once in `App`): shown when an
  import missed lines or matched nothing (in which case no playlist and no backup were made). It
  opens over the playlist's page, which is already open. A 600-weight summary line ("Entries added to
  “Road trip”: 9 of 12", or "No playlist was made: …"), a 12px `--text-muted` heading "Not imported:
  3", then a list in a 1px `--line` box (`--radius-control`) that scrolls past 280px. A row is two
  columns: the line number ("Line 12", 12px `--text-muted`, tabular) and, stacked, the label from the
  file's `#EXTINF` (else the path) at 14px with ellipsis, the path under it in 12px `--text-muted`
  when there is a label, and the reason in 12px `--text-muted` ("File not found", "Not in your music
  folders", "An internet address, not a file"). The first 200 lines show; "…and 25 more. “Copy list”
  copies them all." follows. Footer, right-aligned: *Copy list* (a `copy` icon, quiet button; copies
  every line, one per line as `<line>: <path> [<label>]`) and *Close* (the accent button).
- **Privacy**: the lines name the user's files. They are shown and copied here and never written to a
  log.

### 2.13 Tag health (V2 M5, T40)

*Tag health* is a page in the Local group (route `local-tag-health`, shield-check icon, after
*Folders*) that lists what is wrong with the tags of the Local library and offers to fix it. It
renders like any Local page, in the semantic tokens and the shared controls; no mode changes it.

- **Entry points**: the sidebar's *Tag health* entry (one of Local's pages), with the issue count as
  a to-do (§2.17, SB-D12: the 6px `--warning` dot, a 6px gap, then the number in 12px 700 `--text`
  tabular figures; none at 0), its name carrying it ("Tag health, 3 issues"). Under its source's
  line, the dot and number move onto that Show more ("Show more, Tag health: 3 issues"). In the
  collapsed rail it is in Local's flyout, count and all. Right-clicking it offers *Hide the issue
  count* / *Show the issue count*, as does a switch under the *Tag health* row on Local's card in
  Settings → Sources; hidden, the sidebar shows no dot or number anywhere. The card's description
  gives the count either way, and its *Review* button opens the page. The Hi-Fi Rack shell has no
  sidebar, so there the Settings row is the way in.
- **Page** (redrawn 2026-12-22, its rows 2026-12-23): the usual heading with a 14px line under it ("3 issues
  in 120 files checked", then a 13px `clock` and how long ago), *Rescan* on the right (disabled while Local
  scans) and, with two fixes or more, the primary *Review 3 fixes*. Heading, list and Ignored section stop at
  960px. The issues are in sections by what they do to the library: *Splits your library* (one thing under two
  names), *Differs inside an album*, *Missing*, *Tags cannot be edited*. A section is a 16px heading button
  (its name, a pill count on `--surface-3`, a 15px muted chevron) that folds it, and its rows in one panel
  (`--surface-1`, a `--line` border, `--radius-card`, hairlines between rows). No explaining lines: the rows
  show what is wrong and what would change.
- **A change** (`ValueChange`), the page's one mark, on closed rows, in open ones and in the dialog: the old
  value as a chip on `--surface-sunken`, struck through, a 15px `arrow-right` in `--accent`, the new value at 600
  on 17% accent with a 55% accent outline. A value that is not there is a dashed chip ("Not set"); one still to
  choose is dashed in the accent ("you choose"), and the old ones are not struck then, since one may stay.
  Chips are 7px round, 210px at most, cut with an ellipsis (the whole value is the tooltip).
- **A closed row** (`TagHealthRow`) is one button: a 44px picture (`TagThumb`: the album's cover, a stack of up
  to three for the whole library's, a dashed square with `image` for a missing cover), the title at 600 over its
  kind and artist in 12px `--text-muted`, the change, "12 files", a chevron. A right click opens its menu
  (*Edit tags…*, *Ignore*). While its files are written the change gives way to "Saving 3 of 12…" and a 2px
  accent bar along the row's lower edge; a change behind another says "Next in line"; written, a check in an
  accent disc and "Everything saved (12)" until the check has run again; refused, the reason in `--danger`.
- **The open row** (`TagBench`; one at a time) is a card in the panel: 8px margin, a 38% accent border. Its head
  has a 58px picture, the *problem* at 16px over what it is about, the primary button and the `…` menu. The button
  says how much it writes ("Change 12 files", "Mark 9 albums") and writes at once: the list below is the
  confirmation. The row closes and the page stays free for the next one; a row whose own files are still
  being written has its button off until they are. Under the head, one of:
  - **The values as tiles** (a radio group, side by side): a 20px disc, the value at 14.5px 600, its number of
    files under it. Chosen: 14% accent, a 1.5px accent outline, the disc filled with a check. Where files of an album
    disagree a last tile, *Something else*, opens a field. A cover has *Image in the folder* and *Choose an
    image…*. Nothing is chosen where the check has no answer.
  - **A field** where nothing was found (year, album, artist): a well with the field's name inside, 15px 600.
  - **Nothing**, for titles (each song has its own field, filled in from its file name), numbers in order, and
    files that cannot be edited (one line says why).
- **The songs** (`TagBenchList`): a 36px head on `--surface-sunken` with a box that ticks all and "24 of 24 songs
  picked", at the right "49 already say “Punk Rock”"; then rows with a 40px cover, title over artist and album,
  and the change. **The cover is the tick**: an 18px accent disc with a check on its lower right corner, cut out
  with a 2px ring of `--bg`. A click on the row leaves it out: grey cover at half strength, an empty disc, the old
  value and "stays as it is". Numbers in order have no ticks (half of an order would double numbers). The list
  is 302px high at most, five rows and a bit of the next, and scrolls in place.
- Under 620px of page width (a container query) a row's change drops under its title, the tiles wrap, and the
  button goes under the head.
- **Worth a look**: hints that may be right as they are, in a dashed panel with no fill, "Not counted" beside the
  heading: a genre spelled two ways (OxiTide reads the spellings as one, so it only matters to other players) and
  "9 albums look like compilations" (its rows are albums, "Album → Compilation"). They are in no count, and the page still says *Your tags look good* when only hints are left.
- **Long lists**: only a window of rows is in the page (the first 100, 100 more whenever the end of the
  list scrolls into view), as the Local lists page, so thousands of issues stay smooth. A refresh keeps
  which sections are folded, and the open row with its choice.
- **Ignored**: a folded section at the end ("Ignored (4)", the same heading button) that opens to a
  muted explanation and one row each (label, kind, *Undo* with `undo-2`, the same compact `Button`).
- **Empty states**: Local off or without folders (text and *Set up Local*), a library with no finished
  check yet, "Your tags look good" (an h2 with the number of files checked under it in `--text-muted`), and a failed read (the shared error line with *Retry*, above the last good list when there is
  one).
- **The dialog** (`TagFixDialog.svelte`, the shared `Modal` in its `form` layout, 680px, 94vw at most, with an
  accent chip before the title) is *Review fixes*: after a line that says how many files change, a list with a
  16px checkbox, the picture, what the issue is about and field by field the change; an unticked one drops to
  55%. The button counts the ticked ones. It also opens with the report when a file of an open row's job failed.

  A line says how many files are left out because their identity depends on their tags. The footer
  holds Cancel and the primary button, the shared `Button`, as the tag editor's does. While it runs
  the buttons are off and the footer's 12px line reads "Saving 3 of 12…". The report is the tag editor's (§2.11): one 600-weight summary line, the files
  that failed with their reasons in words, *Restore* and *Retry the failed files*. Another running
  job (busy) is a plain message on the confirmation, which stays open.
- **Privacy**: a label, a value and a file's title are the user's own tags. They are shown as text and
  never become a message key, an id or a log line.

### 2.13a Genres in Local's lists (2026-12-23)

- **One filter field** on Local's Tracks, Albums and Artists (`GenreTagFilter`; owner, 2026-12-23, after two earlier
  ones): Explore's search in small. TIDAL's lists keep their plain field, because their songs carry no genre.
  - **Header** (app.css `.page-head.with-lip`): the field and the page's other tools stand on the title's own line. The
    lip hangs beside the summary and into the header's 24px margin, so one row of genres moves nothing below. On Tracks
    the *Sort* key, *Now playing*, shuffle and play are there too; a sort's chips take a line of their own under it.
  - **Field**: 38px high, 230px wide at rest and a plain field; used (focused, or with text or a tag in it) it widens
    once, to at most 420px. No mark and no source colour: those belong to Explore, where the sources meet (owner).
  - **Lip** (`LipOutline`): field and lip are one well (§2.19) cut from one shape, as Explore's, with every field's
    1.5px accent ring and a soft accent light behind (32%, 22px blur, at 60%; 35% behind the panel). On focus the field widens over
    `--dur-view` and the lip follows half a `--dur-state` later; closing runs the other way round.
  - **Offers**: a row of 26px pills (round as the keys on Explore's lip; owner), **dashed** in 45% accent, each with how many of the page's rows it leaves,
    the largest first, or those the text names; for words that name none the lip goes in, and it is a plain filter.
    The lit one has a full accent outline and a `Tab` keycap. An
    edge the row goes past fades over 22px; with more than three, the field's right end says how many
    ("2/12", 11.5px) and has a chevron.
  - **All genres** (the chevron): the lip slides out to the field's sides and the steps straighten into one panel. Names
    on the left, numbers on the right, in columns of at least 126px and 28px rows, seven of them at most; more fade
    out at the bottom, with no scroll bar. The lit one is a pill on 17% accent. Only this moves the list.
  - **What Tab adds** stands in the field in `--text-muted`: the rest of the name after the text that starts it, all of it
    after a 12px `arrow-right` where the text is a word further in, or the name alone in the empty field.
  - **Tags**: a genre taken is a **solid** pill at the field's right end, so the text always starts at the left. 28px,
    on 17% accent with a 55% accent outline, and a 20px × button. They keep to one line and at most 62% of the
    field; earlier ones fade out at the left. What is offered next is what goes with those already there.
  - **Keys**: nothing is lit until a letter, an arrow or the chevron asks, so Tab passes through the field. Tab takes the
    lit genre; ↑ ↓ light another, by the columns in the panel, as ← → do with the caret at the text's end; Enter and
    Escape keep the words and close the lip until the next letter, arrow or click; Backspace in the empty field takes
    the last tag away.
- **Search** (`GenreHits`): the genres that have the word as raised keys with their number of songs, above the songs; one
  opens Tracks with that genre as a tag.

### 2.14 The combined Home and Local mixes (V2 M6, T45)

- **Home is every source's.** Order, top to bottom: the masthead and Jump back in (unchanged), Local's
  one row ("Mixes from your library", at most 13 cards, *See all* opens the Mixes page), TIDAL's personal
  rows, then TIDAL's editorial rows under the "From TIDAL" eyebrow. Every block is a `.block` shelf that
  rises in with the same stagger. With TIDAL signed out the last block is one compact row (below); with
  Local off the page is what it was before.
- **The Mixes page** (`views/LocalMixes.svelte`, 2026-12-22; a Local page after *Tracks*, icon
  `cassette-tape`, which TIDAL's *Mixes & Radio* has too): the page heading with a 14px line ("Made from
  your files and what you play. New picks every day at 13:00."), then a section per family, each a 20px
  heading with a 13px `--text-muted` note beside it and 30px below:
  - *For you* and *By sound*: mix cards in a grid, five across, six from 1240px, then 4, 3 and 2 as the page
    narrows (container queries). The grid runs 12px past the page's edge on both sides, so the covers line
    up with the headings. A mix the plays do not make yet keeps its place after the others: a dashed
    square with a `clock` and what it waits for, its name, "Not yet".
  - *Artists*: round portraits (`ArtistPortrait`: the looked-up picture, else a cover of the artist's own),
    eight across, with the name (13.5px 500, two lines) and "Artist mix"; they lift 3px on hover.
  - *Decades* (oldest first, set as numerals) and *Genres*: Explore's tiles (`PageLinkGrid`), with the artists
    most of the mix is by under each in 12.5px `--text-muted`.
- **The mix card** (`LocalMixShelf.svelte`) is a carousel card (210px, 12px padding, the cover's radius
  `--radius-card`) or, on the Mixes page, a grid cell. Its cover is by what the mix is (`MixCover`); under
  it, the title (500 weight, one line, ellipsis) and the artists most of it is by in `--text-muted` 12.5px
  (two lines; the track count when no artist is known). The cover is the card's tab stop and opens the mix;
  the 40px accent play button rises from the cover's bottom-right corner on hover or focus, like MediaCard's.
- **A mix's cover** (`MixCover`), on the card and the mix's page:
  - `MixMosaic` for every mix that is a set of albums: one cover fills the square; two sit side by side;
    three are one tall left cell and two stacked; four make a 2×2. Cells are 1px apart on `--line`. No cover
    draws `Cover`'s placeholder.
  - `FlowCover` for a flow: a landscape of waves on a dark square in the band's hue (`--flow-calm` 235,
    `--flow-steady` 165, `--flow-lively` 38), long and low for calm, short and tall for lively. Eleven rows of
    the same line run back into the distance, each smaller, higher, slid sideways, thinner (2 down to 0.5 units
    of 160) and fainter, and each hides what is behind it. The rows fade out over the outer 14%. Three covers
    sit small in the bottom-left corner, overlapping. Static SVG, no filter, no motion.
  - `SeedCover` for *Similar vibe*: the song's cover in front (56% of the square), two of the mix's others
    behind it, turned 5° and darkened, on the song's own colour (`coverTint`).

  Both are pictures, so they stay dark in the light theme.
- **The mix card's tint** (T47): the hover wash is MediaCard's (`--card-tint` at 34% fading to 15% and
  out), and its colour is the **most common colour of the mosaic's covers**. Each of the up-to-four
  covers goes through `coverTint` (its cache and queue, prefetched as the card scrolls into view;
  `local:` covers are analysed for this card), and `commonTint` groups the answers: colours within
  ΔE 0.08 of each other in OKLab count as one, the largest group wins, a tie goes to the first cover.
  The accent stays until every cover has answered, and when none can be read. A *Similar vibe* card
  asks for its song's cover only; a flow card has its band's hue and asks for none. The card only: the mix
  page header takes no tint. In forced colours the wash is gone and the button is ButtonFace.
- **The compact rows** (TIDAL signed out; Local on with no shelf yet) are one line in a bordered
  `--surface-1` box (`--radius-card`, 12px/16px padding): a `--text-muted` sentence and, after it, a
  `--surface-2` button (sign in) or a `.view-all` text link (browse albums). They take no shelf height.
- **The sign-in panel** (T45 1, owner 2026-12-05): when TIDAL is the only source and signed out, the
  invitation is Home's one block, so instead of the compact row it is a centred panel (max 30rem, 32px
  from the masthead, 32px/24px padding, the same `--surface-1` box and `--radius-card`): a 52px round
  `log-in` badge (accent at 14% behind an `--accent` icon), "Sign in to TIDAL" as a 20px `h2`, the
  invitation sentence in `--text-muted`, and the primary `Button` (`log-in`, full size). Home never
  turns back into the full sign-in page; Sign in opens Settings at TIDAL's sign-in form.
- **The mix page** is a Local list page: `DetailHeader` (kicker "Mix", the mix's cover as above, the track
  count as its stats line, Play and Shuffle), *Save as playlist* beside them as a `DetailAction`, and
  the Local track table below. A mix that is gone shows an `EmptyState` heading and a button back to
  Home. A local artist's page gains an *Artist mix* `DetailAction` (`disc-3`, TIDAL's artist page
  button's words and icon; the mix is titled "{name} Mix" as TIDAL's is) only when that mix has
  tracks.
- **Modes:** nothing here branches on mode. Atmosphere, Studio and Rack all take the page and the
  cards through the semantic tokens above; the Rack shell shows Home in its display unmodified.
- **Phone:** *Local mixes* is a Library entry (`cassette-tape`, as TIDAL's mixes) and a tile grid of the shelves (one cover, not the
  mosaic), the mixes by sound after the others; the mix page is `DetailHead` plus the shared track list. A
  *Similar vibe* mix that cannot be made is the head (title) and one centred `--text-muted` sentence saying
  why; the phone has no order switch and no row menu entry.
- **By sound, with no such mix yet** (T48, T50; on the Mixes page only since 2026-12-22): a 13.5px
  `--text-muted` line stands under the heading instead. While fewer tracks are analysed than the mixes need:
  "More mixes appear as your library is analysed: N of M", updating with the analysis (at most every five
  seconds). With *Analyse library* off, that the mixes need it, and *Open the setting* as a text link that
  jumps to that row in Settings. Once nothing is left to analyse (every track analysed, failed or missing
  its file (T51), none waiting on a drive that is away) and the library is still short: "Mixes by sound need
  at least N analysed tracks. Your library has M." Once enough is analysed and there is still no such mix
  the section is not there.
- **The flow order switch** (T48): on a mix page, left of *Save as playlist* in the header's actions, the
  shared `Segmented` control "Mix order | Flow order" (Rack's light-bar keys come with its `.segmented`
  hook). Similar and flow mixes are made in flow order, so they have none. The rows stay while the other
  order loads and swap in whole; choosing an order clears a column sort. The choice is kept per mix until
  the app closes.
- **A similar mix's empty states** (T48): the page keeps its header (mosaic placeholder, "Similar to …",
  no count, Play, Shuffle and *Save as playlist* off) and under it an `EmptyState` sentence: not analysed
  yet; *Analyse library* off, with the *Open the setting* button; or too few tracks that sound like it. No
  reason and no tracks stays the gone state. The page fills itself as the analysis goes on (T50): the
  sentence changes or gives way to the rows in place, with no spinner; filled rows then stay as they are.
- **Similar vibe** (T48) is a menu item with the sparkles icon on every local track's menu (rows, the
  playing track, the queue, Home's resume tiles, History), where Track radio sits for a TIDAL track. It
  is never disabled.

### 2.15 Library analysis (V2 M6, T43)

Local's card in Settings → Sources carries the background analysis, after *Prefer folder image* and
before *Tag health*. It is the shared rows in the semantic tokens; no mode changes it.

- **Toggles**: *Analyse library* (on by default; its help text states the costs: spare CPU while it
  runs, about 10 MB of memory for the track it is on, a few KB per track in the local library
  database, paused on battery on a laptop) and *Pause analysis while playing* (off by default). Both
  are ordinary `ToggleRow`s, found by the settings search.
- **Tracks analysed at once** (owner, 2026-12-05): right after the toggles, a `SettingRow` with the
  shared `Select` (140px) of "1 track", "2 tracks", "4 tracks" (1 by default). Its help line says it
  applies while nothing plays, that more finishes sooner but uses more of the processor, and that
  playback keeps it to one at a time.
- **Reshuffle time** (T48): after the progress row, *Mixes reshuffle at* is a `SettingRow` with the shared
  `Select` (140px) of the 24 hours, written as the interface language writes a time of day on the
  system's 12- or 24-hour clock.
- **Clock times** (T50), everywhere (this picker, History's rows, the stats' peak hour, tooltips and hour
  marks, notice and backup dates), follow the operating system's 12- or 24-hour choice; the language still
  words them. While the choice cannot be read they are the language's own (the stats' hours stay 24-hour).
  A date beside a time is written as before.
- **Progress**: a plain *Analysis progress* row (no control) whose `below` holds up to five 12.5px
  lines: "Analysed N of M" in `--text` (failed tracks count as done), "N tracks couldn't be analysed"
  when there are any, "N tracks wait for a drive that's away" in the same `--text` when there are any
  (T47), "N tracks' files are missing, so they can't be analysed. Rescan to find them again, or use
  “Forget missing” to remove them." in the same `--text` when there are any (T51: deleted or moved from a
  connected drive; missing tracks are not counted as done), and the state in `--text-muted` ("Analysing…", or why it waits: a scan, playback settling, an
  AutoMix transition, battery, *Pause analysis while playing*, the playing drive, off). No state is
  said once every track that can be analysed is done; an empty library reads "No tracks to analyse
  yet." The row is absent until the first status arrives, and it follows the backend's change event
  (at most one a second, held while the window is hidden to the tray), so it never animates or counts
  up on its own.

### 2.16 Casting to TIDAL Connect (V2 M6b, T64, T66)

While a device plays the queue, every playback surface keeps the song, artist and artwork and says
where it plays, **naming the device once per view** (the owner, 2026-11-30): the cast chip carries
the name and *Stop*; the other surfaces mark the cast with `cast` and the tier. The reference is TIDAL's
own app while it casts: the song stays, the output button is marked and the quality stays on the
bar. Semantic tokens only; no mode branches. Icons: Lucide `cast` for casting and the section,
`speaker` for a device.

- **Output menus** (the player bar's quality menu, and Settings → Playback → Output), under the PC's
  outputs: a "TIDAL Connect" section. With *Show Connect devices* off it is one line that turns it on
  (a menu item with a muted second line; in Settings a muted 12.5px line and a `Button`). On, it
  lists devices while the PC browses: the one used last at once, "Looking…" until found, "Not found"
  when the 5 s browse ends without it. A device that cannot be chosen is disabled with its reason as
  the second line. Signed out of TIDAL (T68) the devices stay listed, disabled with no second line,
  and under them "Sign in to TIDAL" (`log-in`; a menu item that closes the menu, in Settings a
  `Button`) opens Settings → Sources at TIDAL's sign-in form, as Home's invitation does. The playing device is first, accent-selected with a check (Settings: a 7% accent
  wash, `check`, and a *Stop* button; menu: a *Stop casting to …* item under it). The other devices
  stay choosable while one plays: picking one moves playback there with no *Stop* first (T66); only
  while a cast connects are they disabled ("Wait until <device> has connected"). Below: "Looking for
  devices…" / "No devices found", *Search again*, and on Windows the firewall line until a device is
  known. In the menu, casting, turning the section on and searching keep it open. While casting, the
  menu's tiers are disabled, its note says the device streams for itself, and no PC output is checked;
  picking a PC output (the one checked before the cast too) moves playback back to the PC.
- **Player bar** (`CastStrip.svelte`; the owner, 2026-12-01): a chip in the controls row, right of
  the transport, centred in the room between it and the right-hand controls; the bar keeps its
  height. It is built like the quality plate and sized to sit with the transport's 32px glyph (T68:
  26px read tiny in an 80px bar): 32px, 16px radius, hairline; 10% accent wash over `--surface-1`,
  45% accent border, a 16px `cast` in the accent, the device's name in 13/600 with an ellipsis (the
  cast mark says "playing on"; the sentence "Playing on <device>" is the status and the tooltip; the
  mini player shows the sentence), and *Stop* as a 24px key inside its right end (12/700 on
  `--surface-3`, 3px from the chip's edge, accent on hover, the floor light under it like any bar
  control). Connecting, reconnecting and stopping show their sentence and mute the icon; connecting
  has no *Stop*, stopping disables it. Its slot is a `cast` size container with a 64px floor, so the
  transport holds dead-centre as without a cast wherever both sides fit, and the chip sheds by the
  slot's width: the text ellipsizes; under 184px (the same 83px of text room as before) it leaves
  the eye (still the status and the tooltip) and *Stop* becomes a 24px round key with a filled
  `square`. That compact chip (62px) is the floor at every width: where the sides only just fit, the
  transport gives way to the left rather than the chip leaving, and under the bar's 800px tier the
  slot holds 64px taken from the title, so *Stop* stays on the bar once the plate goes (640px).
- **While the device starts or buffers** (T68) the line beside the time, the PC's "waiting for
  network…", says "Starting on <device>…" until the device has been heard playing the track, then
  "Buffering on <device>…" (the engine reports both as buffering; `lib/castStart.svelte.ts` tells
  them apart). The bar's chip keeps the name; the mini player's chip and the Rack's display line say
  the sentence, the chip with its icon muted.
- **Under the artist** the third line stays what it is on the PC ("From …"); the chip names the
  device (T66: T64's "<device> · <tier>" line there named it twice).
- **Quality plate:** 30px since T68 (up from 26px with the chip, so the two pills read as one family;
  a 32px plate looked heavy among the right zone's 30px controls), its type a step up (11/800 tier,
  12px format), a 14px `cast` while casting. Casting: accent border and 16% accent fill (a `Highlight` outline in contrast themes),
  `cast` + the tier; no format, BP or DSP segment. The tier is the track's, capped by the quality the
  cast began with; never a sample rate or bit depth.
- **Now Playing** (the bar's chip shows under it): an accent-bordered badge, `cast` + the tier, in
  the quality badge's place; the device's name is its tooltip only. **Mini player:** the whole chip
  under the track (no `cast` container there, so it never sheds).
- **Queue:** a Local row carries a bordered 11/600 label "Not on <device>" before its artist, with its
  cover, title and artist at 50%.
- **Settings → Playback:** Volume leveling, Equalizer, Crossfade and AutoMix each start with a 12.5/600
  line, "Not applied while casting" (`cast`, 7% accent wash, hairline under). Their controls stay live.
- **Quit dialog** (`CastQuitDialog.svelte`, the shared modal): the sentence, two stacked full-width
  choices (*Stop playback on <device>* in the accent and focused; *Leave it playing* on `--surface-2`
  with "It may stop after a while" in 12px muted), then "Don't ask again" and *Cancel*.
- **Reattach banner** (`CastReattachBanner.svelte`): the first row of the notice area, a notice row
  with an accent `cast`, "Still playing on <device>?", *Reconnect* (accent) and *Stop it*. No dismiss.
  In the mini player it sits at the window's top by itself.
- **Notices** are the usual toasts: failures as errors, "didn't respond", the Local count, "still
  playing" and the device ending the cast itself ("Casting to <device> ended on the device", worded
  for both a stop on it and another app taking it over) as info.

### 2.17 The sidebar's sources block (spec 2026-12-09, SB-D1–SB-D12)

The sidebar runs, top to bottom:
- the top row: the wordmark, then back, forward and collapse as 26px squares 2px apart (18px
  chevrons; `--surface-2` on hover, 38% while disabled). Back and forward joined this row on
  2026-12-16 (owner, side chat #5, variant A); their own row went, freeing about 32px. The rail
  keeps only the collapse button over the logo. 22px separate this row from Home (a 20px margin
  and the column's 2px gap; 2026-12-18, owner: the pages started too close under the wordmark),
  on the rail too, so nothing moves as the sidebar collapses or expands;
- the shared pages: Home, Explore, History and Settings (Home no longer hides with TIDAL);
- the first rule, holding Arrange sidebar's pencil;
- the sources block: one ordered list of sources, with *OxiTide playlists* (§2.10) as a section
  among them (first by default; 2026-12-17), each section parted from the next by a rule.

Every element reads the semantic tokens, and none branches on mode.
- **First rule:** the 1px `--line` divider under the shared pages, with Arrange sidebar's 24px
  `.mini` pencil (14px icon) at its right end. It stays the first rule whatever sits under it
  (2026-12-17: the playlists can move down or be hidden). The pencil is at opacity 0 until the
  pointer is over the sidebar, or it has the focus. The line then stops 30px short of it.
- **The playlists among the sources** (2026-12-17): Stacked shows OxiTide playlists exactly where
  Arrange put them, as one more block that glides with the sources. The Switcher and the rail
  take the first source's place, so the playlists show above them only when they come first, and
  under them (after the open source's pages) otherwise; their stored place is kept. The eye hides
  them at rest, the rail's button too; they stay in the add-to-playlist menu and in search.
- **Marker slot** (`SourceMarker.svelte`, the only place its look lives; `sourceStatus.ts` picks
  what it shows): a 20px box, the nav icon's column in Stacked and the flyout, so names line up
  with page labels; the small 12px box after a Track key's logo or name. No source colours and no
  glow (AR-1). By precedence:
  - **needs the user / failed:** a flat 6px dot, `--warning` / `--danger`;
  - **the current track comes from the source** (paused too): where the source shows its icon
    (Stacked, the flyout, Arrange, the Track keys, the rail), the icon takes `--accent`
    (`Highlight` in forced colours, a `--dur-state` colour change) and stays put, so the source is
    still found at a glance (owner, 2026-12-16; the record hid it). A source with no icon would
    show the record, `NowPlayingMark` at 16px (turning while playback runs, easing to a stop on
    pause, still without ambient motion);
  - **working:** a 13px ring, a ~2px stroke (conic fill under a radial mask) in `--text` that fills
    clockwise to the progress over a `--text-muted` 32% track; a steady 30% while the size is not
    known. `--marker-progress` is a registered number (tokens.css), so with motion it moves on
    over 400 ms linear;
  - **at rest:** the source's icon (18px, the row's colour; TIDAL's mark, `hard-drive` for
    Local, as in Settings → Sources), in Stacked, the flyout's head and Arrange (owner,
    2026-12-16). The ring and the dots take its place, with the same fades; playing colours it.
    A Track key and a rail key show nothing in the slot at rest.
  - A playing source that also scans shows that it plays (the coloured icon, or the record),
    and its words still say "Scanning 42%".
  - **One record in the sidebar** (2026-12-16; 2026-12-18): when the row the queue was started
    from is listed (an OxiTide playlist; a TIDAL playlist while TIDAL is expanded, or selected in
    the Switcher, and its tree draws the row, scrolled out of view or not), that row holds the
    record. A coloured icon is no record, so the source keeps it (2026-12-18, owner: the source
    still plays, and the colour is how it is found); only a source shown with the record would
    give it up and fall through to its next state (`showsCurrent`). The source's words and its
    accessible name do not change. The row's accessible name then also says "Playing" or
    "Paused" (`nav.playlistWithStatus`).
  - **Forced colours:** the record and the ring in `Highlight` (the ring's track `GrayText`), the
    dots `CanvasText`.
- **Stacked** (default): each source is a row with its 8px by 9px padding, the marker slot, then its name
  (11.5px, 800, 0.14em tracking, uppercase). A closed row is `--text-muted` with the
  `--surface-2` hover. An expanded row is `--text` and keeps the hover. Each name expands or
  collapses its own source, so any number can be open, none included (owner, 2026-12-16);
  moving to a source's page expands it beside the others.
  - **State words:** sit at the row's end in 11.5px 600 `--text-muted` tabular figures ("Scanning
    42%", "Offline", "Drive not connected"), with the detail as the tooltip.
  - **Chevron** (2026-12-16): a 14px `chevron-right` in `--text-muted` at the row's very end
    (after the state words, 6px from them), shown on hover and keyboard focus so a closed name
    reads as something that opens. It points right while closed and turns down while open: a 90°
    rotate over `--dur-state`, `--ease-in-out` (transform only; none in Studio or with reduced
    motion). Its slot is kept while hidden, so the words never shift. Not in the Switcher (its keys
    are tabs) or the rail.
  - **The open source's column:** its pages (nav items), then *Show more / Show less* (12.5px 500,
    indented to the labels, with a chevron) when pages sit under the line, then for TIDAL the
    *Playlists* heading with `+` and the view button, then the tree. 6px of air follows before the
    next source's name.
  - **The tree's line** (SB-D11, 2026-12-16): the tree's first five top-level entries show (a
    folder counts as one; the line is set in Arrange), the playlist played from or open (or the
    top-level folder holding it) stays listed past it, and the same *Show more / Show less*
    follows the tree, with the hidden count as a size (12px, 80%, tabular) while collapsed. A
    drag resting on it shows a closed source's spring, then opens it.
- **Switcher (Track keys):** the sources are keys in a recessed track: 2px 3px 4px padding (§2.18's plate gaps), 2px gaps, an
  11px radius, `--surface-sunken` with `--shadow-sunken` (a shaded well and a 1px inset `--line`).
  - **Keys:** equal width (`flex: 1 1 0`), `--radius-control`. Each is at least as wide as what it
    shows, so keys that do not fit wrap to a second row (`flex-wrap`, no JS). Closed keys are
    `--text-muted` (`--text` on hover), the open key `--text`.
  - **What a key shows** (2026-12-18, owner; Arrange's "Keys show", `SidebarLayoutPrefs.keys`): **Both** (the default), the name over the source's logo
    (its catalog icon: TIDAL's mark, `hard-drive` for Local) at 20px, the name resting 1px over it
    (the logos' own top space makes that read as about 4px), in 48px keys; **Logo**, the logo
    alone at 22px; **Name**, the name alone. With one of them the keys are 36px, the height of
    Arrange's source rows. The name is 12px, 800, 0.08em tracking, uppercase, with an ellipsis. A
    source with no logo shows its name. Every key keeps its name as its tooltip and its name and
    state as its label.
  - **Playing:** what the key shows takes `--accent` (`Highlight` in forced colours, a
    `--dur-state` colour change): the logo, or the name where it shows alone. No record and no
    push.
  - **Work ring and dots:** the small marker (12px box, 10px ring), 5px after the logo, or the
    name where it shows alone, centred on it, with the marker's own fades. Same precedence as the
    marker slot.
  - **The plate:** the open key sits on a raised plate, the choice control's (§2.18):
    `--surface-raised` with a 16% `--accent` wash and `--shadow-raised` (lit from above: a light
    top edge, a contact shadow and a soft drop shadow; owner, 2026-12-16). In forced colours it is
    framed in `Highlight` and the track in `GrayText`.
  - **State words:** the open source's words sit on a 12px 600 `--text-muted` line under the
    track. Its pages follow.
- **Rail:** the same Track keys, small and in one column: a 1px 2px 3px-padded track (10px radius), 44px
  keys with 2px of side padding. The open one is on the plate.
  - **Logos** (2026-12-17, owner, prototype `rows-and-rail.html` option A): each key shows its
    source's catalog icon (TIDAL's mark, `hard-drive` for Local) at 20px, centred, in place of
    the 9px name. The key keeps its label (name and state), tooltip and flyout. A source with no
    icon would keep the name, pushed 8px up over its marker.
  - **Playing:** the logo stays put and takes `--accent` (`Highlight` in forced colours, a
    `--dur-state` colour change); no record, no push.
  - **Work ring and dots:** centred under the logo (owner), in a 12px box with a 10px ring: the
    logo moves 6px up (the push, 260 ms) and the marker sits 2px under it, inside the 44px key.
    It never takes the logo's place, since on the rail the logo alone names the source. Same
    precedence as the marker slot.
  - **Flyout:** pointing at a source (hover intent: 140 ms in, 260 ms out; off while hover panels
    peek the rail) or clicking it opens a 200px flyout beside the rail. It uses the context menu's
    surface (`--surface-float`, `--glass-blur`, 1px `--line`, `--shadow-panel`) and is kept
    inside the window.
  - **Flyout contents:** a head with the marker slot, the name and its state words over a `--line`
    rule, then every page as an 18px-icon item. A rule separates the pages under the line.
  - **Not in the rail:** TIDAL's tree; OxiTide playlists keep their one menu button.
- **Arrange sidebar** covers OxiTide playlists (`OwnArrange.svelte`) and the sources
  (`SidebarArrange.svelte`), each in its place. Back and forward disable, and the shared pages rest at 38%
  opacity and are inert.
  - **Bar:** "Arrange sidebar" (13px 700) on an accent plate (8% wash, 24% inset ring) with
    Reset (undo) and Done (check, `--accent`), where the playlists rule's pencil was.
  - **OxiTide playlists** are a section in the sources' list (2026-12-17): a section row with the
    `list-music` icon in the marker's 20px box, "Playlists" in the sources' small caps (the label
    and tooltip say "OxiTide playlists"; the full name did not fit), a chevron, the eye and a
    grip. Drag or Alt+Up/Down moves it anywhere among the sources. Opened, it shows every
    playlist as a 33px row with the line among them: a 26px pin toggle (16px `pin`; faint at 42% while
    unpinned, `--accent` with a 30% accent fill while pinned), the name, the record if played
    from (the name then `--accent`), and the grip on pinned rows only. Rows under the line are at
    60%. Pinned rows and the line drag; unpinned rows do not.
  - **Picks** (2026-12-18, owner): "Show sources" with Stacked | Switcher, and, while the
    Switcher is picked, "Keys show" with Logo | Name | Both. Each is the choice control's medium
    size (§2.18) under its label (12.5px 600 `--text`, 6px over it), with a 2px `--accent` rule on
    its left (Arrange's colour, the bar's), 9px from the label. 10px of air above the first, 12px
    between them and 14px before the source rows. Reset keeps both picks.
  - **How it works** (2026-12-17): one sentence in a tip behind an (i), a 24px `.mini` `info`
    button beside the bar's title (`aria-expanded`, `aria-controls`; `--surface-2` while open).
    It opens on hover and keyboard focus; a click keeps it open (touch) and a second click, Esc
    (before Esc ends Arrange) or a click elsewhere closes it. The tip hangs 6px under the bar,
    full width: 12.5px 500 `--text` on a solid sheet (an 8% accent tint over `--bg`: it covers the
    sidebar's own text, which any see-through fill let show), the `--edge-lit` border, 12px
    corners, `--shadow-glass`, and the open list's 170ms drop. Hidden, it stays in the document:
    every draggable row's `aria-describedby` points at it. It replaced the sources' and the
    playlists' hint lines.
  - **Source rows:** 36px raised keys (`--surface-key` + `--shadow-raised`, 2026-12-17, §2.19; the
    lifted one adds `--shadow-panel`), 4px apart, each with
    the marker slot, the name in small caps, a chevron (open: its pages show under it), the eye
    (`eye` / `eye-off`; a hidden source's row dims to 55%) and a grip.
  - **Pages:** the old edit mode's rows (33px, indented 8px): the trailing grip, 60% below the
    line, and the line as a 2px accent rule captioned "Hidden below" (`ArrangeLine.svelte`, shared
    with the playlists).
  - **TIDAL's tree** (`TreeLineArrange.svelte`): under TIDAL's pages, a "Playlists" heading (12px
    600 uppercase `--text-muted`), then the tree's top-level entries as 33px rows (a 16px
    `folder` or `list-music` icon and the name, no grip; 60% under the line) with the line among
    them. Only the line moves.
  - **Dragging:** rows of either list drag with the edit mode's gesture. The lifted row is on
    `--surface-2` with `--shadow-panel` (a source also takes a 35% accent ring). Rows of other
    heights slide by the dragged row's pitch (`--dur-micro`, none under reduced motion) and snap
    into place on release.
- **Counts: sizes and to-dos** (SB-D12, 2026-12-16): a size (a playlist's track count, how many
  playlists Show more holds) is a muted 12px tabular number at 80%. A to-do (Tag health's issues)
  is the marker's 6px `--warning` dot (`CanvasText` in forced colours), a 6px gap, and the number
  in 12px 700 `--text` tabular figures; nothing at 0. While Tag health sits under its source's
  line, the to-do moves onto that Show more (between the label and the chevron). A closed source
  shows none: the dot on a source's name means the source needs the user. The user can hide it.
- **Current page:** the shared pages and each source's pages draw the 12% accent tint as a pill of
  their own under the row's content (`.pill`, `data-pill-group` on the group), so it can glide.
- **Motion** (`lib/navMotion.ts`): only transform and opacity; nothing animates its height. All of
  it is Atmosphere's (`appearance.navMotion`); Studio and reduced motion change everything at once.
  - **Opening a source (Stacked):** each source block that stays glides as a unit from its old
    place to its new one (FLIP), 180 ms + min(140 ms, distance / 4), `--ease-in-out`. The opened
    name keeps its place on screen while the list can scroll that far (also without motion; the
    scroll area has `overflow-anchor: none`). If the scroll position changes anyway, the whole
    scroll content glides by that change and each block adds its own move.
  - **The pages that left** fade out as an inert copy where they were seen, in an overlay over the
    scroll area (`.ghosts`; it never adds to the scroll height): 110 ms, `--ease-exit`.
  - **The new pages** fade in where they stay, as one block: 180 ms ease-out, starting when the
    names are 55% through their glide (40 ms when nothing moves). No drift, no stagger.
  - **Switcher and rail:** the plate slides between keys (transform only, `--dur-view`,
    `--ease-in-out`, first placement instant); the Switcher's pages cross-fade in place.
  - **The push** (the rail's): a logo or name moves over 260 ms `--ease-in-out`; an incoming
    marker fades in over 150 ms while rising 5px from 0.8 scale, 80 ms late; a leaving one fades
    out over 150 ms. A Track key's ring or dot comes and goes with the same fades, and nothing in
    the key moves.
  - **The page pill** glides to the new row within its group (180 ms `--ease-in-out`), and between
    groups fades out in one and in at the other (130 ms).
  - **The record's hand-over** between a source and a row (one record in the sidebar) adds no
    motion of its own: a source shown with the record lets it go with the marker's 150 ms fade,
    and the row's record comes and goes with the row. A coloured logo stays.
  - **Outside the sidebar,** the page that opens fades in with a 3px rise over `--dur-state`
    (§2.3, arrival rules), so the sidebar's motion and the page's settle together.
- **Drag a track** onto a closed source's name or key and rest 600 ms: the source opens (the
  playlist folders' spring), so its playlists take the drop. During the dwell the name shows the
  drop ring and wash (2px `--accent` inset, 14% accent) and, with motion, a 20% accent fill sweeps
  across it left to right (`scaleX`, linear, 600 ms); a `Highlight` outline in forced colours.

### 2.18 One choice control and one tab row (2026-12-16, side chat #3)

- **Choice control** (`settings/Segmented.svelte`, 2–4 exclusive options): the sidebar's Track
  look. A recessed track (`--surface-sunken` + `--shadow-sunken`, 2px 3px 4px padding, radius
  `--radius-control` + 3px) holds the options; the chosen one sits on a plate: `--surface-raised`
  with a 16% `--accent` wash over it and `--shadow-raised`, lit from above (owner, 2026-12-16: the
  wash reads on Settings' light glass cards, where a neutral plate was faint, and gives the
  control its own look; the deeper shadow makes it a key standing out of its well). The
  sidebar's Track keys use the same plate. The chosen label is `--text` 600, its icon `--accent`; the others `--text-muted`. With
  motion (`appearance.navMotion`) the plate slides to the next choice and scales from the old
  option's size (transform only, `--dur-view`, `--ease-in-out`).
  - **Sizes:** regular (5px 12px, 13px) for Settings and pages; small (1px 2px 3px track, 3px 8px, 11.5px
    700) for tight spots: History's chart, the playlist picker's duplicates; medium (the regular
    track, 4px 11px, 11.5px 700; 2026-12-18) for Arrange's picks, where the small one felt
    cramped.
  - **Semantics:** one radio group with a roving tab stop (the chosen option, else the first);
    the arrows, Home and End move and choose, and never reach the transport shortcuts. `value`
    null chooses none (the picker's mixed duplicates).
  - **Forced colours:** no plate; the chosen option takes `Highlight` / `HighlightText`, the
    track a `GrayText` frame. **Rack:** its light-bar keys restyle `.segmented` / `.active`, and
    the plate is hidden there.
  - The sidebar's Track keys stay their own taller control, with the same track and plate.
- **Section tabs** (`Tabs.svelte`): History's and an artist's sections. Text buttons (14px 600,
  38px, 26px apart) over a 1px `--line`; the current one `--text`, underlined by a 2px `--accent`
  line that slides to the next tab (transform only: `translateX` and `scaleX` from a fixed width,
  `--dur-state`; none on first placement or with reduced motion; `Highlight` in forced colours).
  Each tab is a route, so it is navigation with `aria-current`, not a tab list. Settings'
  category list and Now Playing's spine are vertical navigation and stay their own.
- **The plate's gaps** (owner, 2026-12-17): a plate in a track sits 1px higher than centred, 2px
  over and 4px under it (1px and 3px in the small size and the rail): its drop shadow fills the gap
  under it and the well's shade widens the gap over it, so a true centre read low. The choice
  control, the Switcher's track and the rail's.

### 2.19 Depth on the controls (2026-12-17, side chat, prototypes `depth-*.html`)

The rule (owner): what you press is a raised key lit from above; what you type into or slide along
is a well; the plate means chosen, on, or how much. Every control keeps a transparent 1px border,
so contrast themes still frame it. Rack skins its own keys and readouts and is not changed.
- **Buttons** (`.tool-btn` in app.css, settings `Button`): raised keys, `--surface-key` +
  `--shadow-raised`, with a `--surface-2` wash on hover. Pressed (`:active`) a key goes 1px down
  and its light goes flat (a 1px inset `--line` only). Primary keeps the accent fill on the same
  key; danger keeps its tint. A key's fill is darker than the plate's (owner, 2026-12-18: the grey
  keys read too light; 4% in place of 11%), so the lit edge and the shadow carry it and what is
  chosen stands out from what you press.
- **Play and Shuffle** (2026-12-18, owner; `DetailHeader` on album, playlist, mix and radio pages,
  and the artist page's hero): the same keys. Play keeps the accent fill, Shuffle the key's fill,
  both `--shadow-raised` and the 1px press. A playlist's closed search button is Shuffle's key.
  Over the artist's artwork, Shuffle and the heart lay the key's fill over a dark glass (70%
  `--surface-float`), so they stay readable over bright art.
- **Dropdown keys** (settings `Select`, `SortSelect`; they share the field class for their size):
  raised keys on the key's fill, sunken (`--surface-sunken` + `--shadow-sunken`) while their list
  is open.
- **The chosen option** in an open list sits on the choice control's plate: a 16% accent wash
  over `--surface-raised`, `--shadow-raised`, 6px radius, 600.
- **Fields and search** (`.search-input`: settings text fields, page filters, track filters,
  Settings' search; since 2026-12-18, owner, every search bar: Home's and Explore's search,
  a playlist's search once it opens, and a dropdown list's filter; and every dialog's field: the
  rename and new folder dialogs, the add-to-playlist picker's name and description, the device
  nickname, the TIDAL sign-in's paste box, the sleep timer's minutes and the tag editor, whose
  chips box is one well round its chips): a deeper well: `--well-deep`,
  with `inset 0 1px 3px var(--inset-deep)`, a 1px inset `--line` and a lit lower lip
  (`0 1px 0 var(--lip)`); hover washes it with `--surface-1`. Focus adds a 1.5px inset ring at 70%
  in place of the old glow: the accent, or the field's `--field-ring` (a scoped search field's
  scope colour, §2.1's Scope switch). The ring is the focus: the app's 2px focus outline is off
  on fields (owner, 2026-12-18: around the ring it read as a double border), and only contrast
  themes, which drop the ring, draw a `Highlight` outline 2px inside the edge. Dropdown keys
  keep the outline. The choice control's track stays the plain sunken well. Profile editor's
  fields keep their own recipe.
- **Switch** (`settings/Toggle.svelte`, the plate switch): a 50 × 26 well (9px radius,
  `--surface-sunken` + `--shadow-sunken`) with two 22 × 20 slots; a 22 × 20 plate (6px radius, 3px
  in from the sides, 1px higher than centred) moves to the slot that is set, with the choice
  control's motion (`--dur-view`, `--ease-in-out`). Off: the plate on the left, a raised key.
  On: on the right, `--accent` with `--shadow-raised`. Only the plate carries a mark (owner): a
  drawn O (r 3.4 in a 12px box) in `--text` while off, an I (a 10px bar) in `--on-accent` while
  on; the empty slot shows nothing. The outgoing mark fades in 110ms, the incoming one over 140ms
  after 90ms, as the plate arrives; none with reduced motion. The marks are `aria-hidden`; the
  control stays a native checkbox with its label. Forced colours: a `CanvasText` frame, the plate
  `ButtonText` off and `Highlight` on, the marks `Canvas`. Rack keeps its lamp key without marks.
- **Slider** (`.plate-range` in app.css: settings `Slider` and the player bar's volume): a 14px
  well (7px radius, sunken, with the lit `--lip` under it) and an `--accent` plate inset 2px
  (5px radius, a 30% white top edge and a small drop), whose end is the handle: a 2 × 6px grip in
  `--on-accent` at 55%. No separate knob; the shortest plate is the 16px handle. Hover brightens
  the plate 7%. The native range sits on top, transparent, with a 16px thumb, so the keyboard,
  `aria-valuetext` and the pointer are the browser's, and the plate always covers the thumb.
  From the middle (`origin="center"`, the equalizer's gains) the plate runs from the middle to
  the value, the grip at the value end; the vertical equalizer rotates the whole slider, with a
  20px well, a 2 × 10px grip and a 148px run (`--well`, `--thumb`). In a settings row a slider
  takes the room beside the text, up to 300px with its value (owner, 2026-12-21). The
  volume keeps its hover glow, a 9px `--accent` at 80% around the well (owner, 2026-12-17), and
  held at 100% (exclusive output) shows a `--text-muted` plate and no glow. Forced colours: a
  `CanvasText` frame and a `Highlight` plate. Rack keeps its faders (the well and plate hide).
  The seek stays the bar's edge line and wave (owner, 2026-12-17).
- **Open list** (`.list-glass` in app.css: settings `Select`, `SortSelect`): glass 6px under its
  key. A 7% accent tint over `--glass-fill`, the `--edge-lit` border, `blur(var(--glass-blur))
  saturate(1.6)`, and `--shadow-glass`: a lit top edge and a faint light rim, a crisp 1px contact
  shadow, a 4px/10px drop and a 20px/44px one (owner, 2026-12-17: over bright art a soft drop
  barely showed, so the edge and the contact keep it lifted). 12px corners and `4px 5px 5px`
  padding: concentric with the chosen option's 6px plate, 1px less on top since the plate's lit
  edge reads as height. Options have 6px corners. It opens with a 170ms fade, a 4px drop and a
  0.98 scale (rising when it opens upward); none with reduced motion. Where there is no blur
  (Studio, Rack, contrast themes) `--glass-fill` is the opaque `--surface-float`. Rejected
  (owner): opening over the key ("moves too much") and a sheet with a well.
  - **The context menu** takes the same material (fill, blur, `--shadow-glass`) and keeps its
    own size, 6px padding and opening.
- **Tokens** (per mode and theme): `--lip`, `--inset-deep`, `--well-deep`, `--glass-fill` and
  `--shadow-glass` (the open list's). Dark: a warm 7% lip, a 38% black shade, a 26% black well;
  light: a white lip, an 18% warm-ink shade, a 55% paper well (2026-12-25; a 10% ink
  well read as a disabled field). Studio Black: a black well with
  no shade and an 8% lip. Studio has no blur, so `--glass-fill` is its opaque `--surface-float`
  (Rack too). Forced colours: `Canvas`, no shadows.
  `--surface-key` (2026-12-18), a key's fill beside the plate's `--surface-raised`: dark 4% warm
  light (11% for the plate), Studio 4% white; light keeps its white paper (the plate's 78%), and
  Studio Black its `#1a1a1a` lift, since no shadow lifts a key there.

### 2.20 Pictures in Settings (2026-12-21, owner; spec `2026-12-21-oxitide-settings-regroup-and-pictures-design.md`)

An option gets a picture when the picture says it faster than words. Two forms, no third:
- **Picture tiles** (`settings/PictureTiles.svelte`): the choice control with a picture over each
  name, for a look. The same radio group, keys (`lib/choiceKeys.ts`), well and sliding plate as
  `Segmented`; 6px between tiles, 5px 5px 7px round them, the plate at `--radius-control`.
  *Compact* tiles sit beside the row's text, at most 300px together (Cover shape); the others share the row's width
  (Mode, Tone, Dynamic color). An option's `hint` is its tooltip.
- **One preview beside its controls** (`settings/Preview.svelte` with a `PreviewPick` per setting):
  a sunken well (170 to 300px, 8px padding; *bare* has none) and the names and controls in two shared
  columns, under the well once the row is too narrow. Settings that change the same thing share one:
  Window layout (player bar, queue, Search bar on Home, hover), Track lists (density, separators,
  quality badge), ReplayGain, the sidebar record. A pick keeps its row's help text as its tooltip and
  for screen readers, and is a search target like a row.
- **The pictures** (`settings/pictures/`) are drawn, never screenshots: semantic tokens, bars for text,
  `aria-hidden`. They move only to a new choice or to act one out, never on their own, and without
  glides under reduced motion. They follow
  the theme, the mode and the cover colour. What can come from the real thing does: Track lists takes
  `--row-height` and the lists' own badge function.
  - `MiniWindow` is the window at its real proportions. For another look (Mode, Tone) it carries
    `data-sample` with that look's `data-mode`, `data-tone` and `data-theme`: `tokens.css` starts a
    sample from the root's values again, so the look's own rules apply to it alone, and the page's
    cover colours are let through. `MiniRack` does the same with Rack's materials and its amber lamp.
  - In Window layout the part a setting changes (player bar, queue, search field) turns to `--accent`
    at 78% for 1.4s, then fades over 600ms. The search field sits where Home has it, at the top right,
    but clear of a floating queue; there is no greeting, which read as a second field.
  - "Expand panels on hover" is acted out once when it is turned on, and again when the pointer enters
    the picture: the queue closes, a pointer opens the sidebar from its rail, then the queue from the
    right edge (4.5s). At rest the sidebar is a rail.
  - Cover shape is Now Playing in the same small window: the cover over its title, five lyric lines
    with one lit, the player bar in its set style, no sidebar.
  - Tone's tiles are dark in the light theme too, because the tones are the dark theme's.
  - Dynamic color's cover is a fixed two-colour stand-in (`--source-local`, `--source-tidal`), so its
    three tiles differ whatever plays. Full differs from Accent-only in the quality label alone.
  - Crossfade is two tracks and one seam, 16 units a second in a 520-unit box, with the engine's
    equal-power curves; ReplayGain is two albums of three tracks (`lib/settingsPictures.ts`).
- Contrast themes: the wells and pictures keep their colours (the page's tokens are system colours
  there) with a `GrayText` frame; the chosen tile is `Highlight`.
- AutoMix's styles have none until AutoMix2 settles them.

### 2.21 The Welcome screen (2.0, owner; spec `2026-12-22-oxitide-welcome-2-design.md`)

What a new major shows once, and Settings → Updates again: a panel over the app, which is dimmed as under the dialogs
(50% black) and one layer below them (`z-index: 9`), in dark Atmosphere whatever the mode. It is a `data-sample`
(§2.20), so it uses the real tokens; its accent is the front feature's own colour, set as `--dyn-primary` (so it glides
as a cover's does).
- **Panel:** 60% of the window each way, between 720 x 520 (the smallest window, which it fills) and 940 x 620, with
  `--radius-sheet`, the lit edge and `--shadow-glass`. Everything in it follows its size (`@container welcome`), never
  the window's. Where it reaches up to the caption buttons it keeps clear of them. A press beside it closes it.
- **Start:** the title (44/750) and one line at the left, the accent key *Show me around* and *Close* at the right. The
  **stack** is History's album fan at a larger size: each sleeve behind the front one 8% smaller and 12% dimmer, as wide
  as the panel (291px a side at its largest, with five) and shorter when that is short. Pointing opens the stack a little and brings a
  sleeve forward (380ms); leaving closes it around that one. Sleeves are drawn art with square corners, as albums have,
  dealt out from a pile at first (680ms). Under it one caption, the front feature's: its name (26 display, 21 in a small
  panel) over one line (17, or 15), both in `--text`. All captions share one place, so longer words move nothing; the old
  one is gone (80ms) before the next fades in.
- **Room:** the Backdrop's recipe (80px blur, the scrim, 1.2s linear) with a layer per colour. A new layer fades in
  *over* the old one, which goes once it is covered: two layers crossing would let the dark through halfway. The
  pointer rests 280ms on a sleeve before its colour starts. A sleeve gives the room only a share of its light (`room`,
  0.37 to 0.8, least for the pale ones), so that `--text-muted` keeps 4.5:1 on every page.
- **A feature's page:** its part of the app at its real size, where it sits in a window (the sidebar at the panel's left
  edge, the menu over the player bar at its lower one, a settings card), and beside it the name (38, or 29) over its
  steps, set like lyrics: 21px/700, or 17, the lit one at full strength, the others at 60%. The steps play one after another (at least 3.2s each) until a click
  or a key. In a sketch only what works is lit; the rest is dimmed to 38%. One accent key a page (*try it*; on the last page *Get started*). Where
  the shell has no such part (Rack), a muted line with an `info` icon says where it is, in that key's place.
- **Mixes** has the sidebar (Local open, *Mixes* lit as the open page) and, under the words, a row of four mix cards
  (`MixCover`'s mosaic and `FlowCover`) or the opened mix's header (its cover, title and *Save as playlist*; Play and
  Shuffle dimmed, as icons only: their words need the room in many languages). The words keep that height (`--shelf`,
  172px, or 110 in a small panel) clear. New picks
  change the covers one after another (420ms, 70ms apart).
- **The line:** 1.5px accent from the lit step to a ring round the part (1.5px at 85%, 9% fill), drawn in 340ms, ending
  in an open arrow turned the way the line arrives. It never crosses the steps' text or an open menu, and stays on
  its part while that moves or scrolls.
- **The small stack:** 54px sleeves in the top right corner, 19px of each other one showing, the same elements in one transform (560ms). A record out of
  its sleeve means "this page is open", like the sidebar's "now playing": only that sleeve's is out, and none on the
  start. Pointing at another lifts it 14% and turns *Up next* into *Go to*. *Up next* is a raised key with a chevron.
- Reduced motion: no deal, no glides, the line at once; the steps still change what they show. Contrast themes: no room,
  framed sleeves and keys, `Highlight` for the ring and the line.

## 3. Where things live

| Concern | Location |
|---|---|
| Tokens | `ui/src/styles/{tokens,modes,themes,fonts}.css` |
| Appearance state | `ui/src/lib/appearance.svelte.ts` |
| Dynamic colour | `ui/src/lib/dynamicColor.svelte.ts`, `crates/oxitide-app/src/{artwork,palette}.rs` |
| Rack shell + units | `ui/src/lib/rack/` |
| Icons | `ui/src/lib/components/Icon.svelte` (inlined Lucide paths, no glyphs) |
| App mark | `ui/src/lib/components/Logo.svelte` (inline SVG; ring = `--accent`, wave = accent hue-rotated −130°, brand colours as fallback; detail steps down by `size`; shown in Sidebar, Rack header, Login; icon-file sources in `crates/oxitide-app/icons/svg/`) |
| Window chrome (Windows) | Undecorated window: `WindowControls.svelte` caption buttons pinned top-right over every shell, `lib/titlebar.ts` drag band (top `--titlebar-h` = 32px; presses on non-controls drag, double-click maximizes). Shells without a top gutter (Mini, Rack, Rack mini) pad their top to `--titlebar-h`; the queue steps down under it. Close hover uses `--caption-close` (platform red). Snap Layouts: native overlay in `crates/oxitide-app/src/titlebar.rs`. Linux keeps the system frame. |
| Covers | `ui/src/lib/components/Cover.svelte`, `ui/src/lib/artwork.ts` |
| Source gate, onboarding, notices | `ui/src/lib/sourceGate.svelte.ts` (the view), `ui/src/views/Onboarding.svelte`, `ui/src/lib/components/{NoticeArea,TidalSignInForm,TidalSignInPanel,LocalFolderList}.svelte` |
| Welcome screen | `ui/src/lib/welcome/`: `Welcome.svelte`, a sketch per part of the app (`Sketch*.svelte`), `features.ts` (what it shows), `stack.ts` and `wire.ts` (geometry) |
| Sidebar sources block | `ui/src/lib/components/{Sidebar,SourceNav,SidebarArrange,OwnArrange,ArrangeLine,SourceMarker}.svelte`, `ui/src/lib/{sidebarLayout.svelte,sidebarPages,sourceStatus,navMotion,sortable.svelte,sortGeometry}.ts` |
| Source state chip, local Info panel, format line | `ui/src/lib/components/{SourceStateChip,LocalInfoPanel}.svelte` (the chip takes `state`, `message`, `activity`), `ui/src/lib/localFormat.ts` (the format line, the plate, the row badge, the size) |
| Page that fails to draw | `ui/src/lib/RoutedPage.svelte`'s `svelte:boundary`: the shared `ErrorState` (message + Retry) in the page's place, padded 32px × 24px; Retry redraws the page. Every mode, no mode branch. |
| Drag and drop | `ui/src/lib/dragDrop.svelte.ts` (controller, `dragSource` / `dropZone`), `ui/src/lib/components/DragGhost.svelte`, `ui/src/lib/playlistDrop.ts` |
| Casting | `ui/src/lib/{cast.svelte,castTier.svelte,connectSection}.ts`, `ui/src/lib/components/{CastStrip,CastQuitDialog,CastReattachBanner}.svelte`, `settings/{ConnectPicker,CastNotApplied,ConnectSettings}.svelte` |
| Save for Later / Collaborators | `ui/src/views/SaveForLater.svelte`, `ui/src/lib/{later.svelte,saveForLater}.ts`, `ui/src/lib/components/CollaboratorsDialog.svelte` (+ `lib/collaborators.svelte.ts`) |
| Rack reference mockup | `ui/design/rack/reference-mockup.html` (open via any static server at the repo root) |
| Phone remote | `ui/remote.html`, `ui/src/remote/` (styles: `remote/remote.css` + component styles) |
| Easter eggs | Oneko + kuroneko: `ui/src/lib/components/Neko.svelte`. Classic gif colours; kuroneko is the same sprite under `filter: invert(1)`; petting hearts are an 8×6 pixel SVG in `--accent` that float up and fade over 900 ms, at most 6 at once, `z-index: 8` like the cats. Jamming cat: `CatJam.svelte`, a 32 px pixel sprite in the player bar's left zone between the track title and the heart, at 100–200 % (Settings → Cat → Size, default 125 %; `pointer-events: none`). It has six coats (`lib/catjamSprite.ts`, chosen in Settings → Cat with `settings/CoatPicker.svelte`). None of them branch on mode; all are hidden under reduced motion. |

## 4. Phone remote (Track 11)

The phone page served by the LAN remote is a separate entry, not a fourth mode. This is its second version (v2.1, spec
`2026-12-31-oxitide-phone-remote-2-design.md`). Reference: `ui/design/phone/reference-mockup.html`; where the two
differ, this text is what was built.

- **Look:** Atmosphere tokens (`data-mode="atmosphere"`) with **Dynamic color (full)**: the PC
  analyses the current cover (`analyze_cover` over RPC, cached on the PC) and the page
  applies the same `--dyn-*` tokens as the desktop through `lib/coverPalette.ts`.
  Components still read semantic tokens only; never `--rack-*`.
- **Room:** `remote/components/Backdrop.svelte` puts the current cover behind every page,
  blurred (56px), slowly drifting (38s alternate; at rest while anything scrolls or the player or the
  tabs move, off under reduced motion), with an accent
  wash at the top (`--remote-wash`: its hue, not its brightness) and the shared scrim
  (`--scrim-top/--scrim-bottom`) as the legibility floor. The whole page lies on it, without the desktop's panels, so
  in the dark a pale cover is held down to a tone of 47% (`lightFor`, `tones.ts`), and the muted text is a shade
  lighter than the desktop's (#c4bbb0, soft text 76%). Covers crossfade over `--dur-mood` after preloading. The blur is drawn once per cover on
  a 96px canvas (`remote/room.ts`), never as a filter on what moves; Safari, which has no canvas
  filter, keeps the CSS one.
- **Theme:** follows the phone's `prefers-color-scheme` (`remote/theme.svelte.ts`; the page
  CSP forbids inline scripts), or is held on this phone in *Remote settings*: Same as the phone, Light, Dark, each
  under a small phone in that look. `themes.css` applies unchanged and the palette is
  re-analysed for the active room.
- **The light look** is the owner's, tuned on the phone (2026-12-31): clear glass and keys of glass over a page with
  much of the cover's colour, and deep shadows (`remote.css`). The numbers, dark and light:

  | | Dark | Light |
  |---|---|---|
  | The page's veil over the cover, top and bottom | 55%, 78% `--bg` | 70%, 76% |
  | Frost behind the glass (blur 18px) | saturate 2, contrast 0.68, brightness 0.66 | 2.4, 0.48, 1.46: a black sleeve is lifted |
  | Fill: small player, keys and search, tabs | `--glass-fill` (50%), 46%, 36% graphite | 20%, 14%, 8% white paper |
  | Raised keys (`--surface-key`) | 4% | 20% white |
  | Shadows (`--drop-depth`) | 1, black | 1.2, warm ink |
  | A cover's glow in the small player | 86%, a pale one dimmed | a dark one laid on thinner, black 12%, at most 63% |
  | An open sheet over the page | 60% `--bg` | 30% warm ink, never white: that would bleach the page |
  | Under a page's title, and behind the tabs | `--bg` | the room's own colour, from the cover's mean colour and the accent |
  | The queue's playing row | `--surface-2` | 9% accent: ink greys a coloured page |
  | Played songs; lyrics that are not sung | 63%; 43% | 76%; 62% |
  | The queue's keys (`--remote-glass-words`): words right on the glass | 75% graphite | 20% white paper |
  | A well with two choices, and its plate | `--well-deep`, raised plate | 44% paper, an 86% white plate; edge and shadow the same all round |

  With so little under the text, the text is what gives way: the muted grey is #463b32, and the accent and the
  quality's colour, which the PC works out for the desktop's thicker veil, are 14% darker. In the dark, a well in the
  glass is 27% darker, for the light plate in it. Empty tiles and the best match are `--lit-fill`. Shadows are `--drop-ink` times `--drop-depth`
  everywhere, so none of them is a black pool on a light page. What lies in a small even gap, as a plate does in its
  well, has no light lip under it and no shadow that falls down in the light: both are read as part of the gap, and the
  plate looks off its middle (owner, 2027-01-01).
- **Readable, measured:** every text has WCAG's 4.5 to 1 over what is really behind it (large ones and the queue's
  played songs 3 to 1), in both looks, with a colourful, a white, a pale and a black cover, and on the glass with a
  plain white or black sleeve lying behind all of it: `node scripts/smoke/phone/contrast.mjs`.
- **Depth** (as §2.19): what you press is a raised key (`.key`), what you choose or slide in is a well (`.well`), and
  the plate in it is what is chosen. What floats over the page is glass (`.glass` in `remote.css`): the page behind it
  blurred by 18px with its range narrowed (`--remote-frost`), so a white sleeve cannot wash the text out, a lit edge,
  and a light that falls on the upper edge (`--spot`). Without blur its fill is opaque.
- **Contrast themes** drop every gradient and shadow, so there the glass is plain `Canvas` with an edge, keys, wells and
  messages have a 1px edge, the plate a 2px `Highlight` frame, and what is on the accent keeps the page's own colours,
  or the theme lays a patch over the word. The room and the cover's glow in the small player are not drawn.
- **The focus** goes along: into the player (its chevron), the queue or the lyrics (the chosen word), a sheet (its first
  row, or the sheet itself while that loads) and a page (*Back*), and back to what opened it. It has a 2px ring in the
  accent once keys have moved it, never after a finger. A page scrolls so that what has it is never under the top or
  behind the bottom, and the bottom comes back when the focus gets there.
- **Large text:** Android's own text size goes up to twice the usual, and Firefox follows it. What is as high as its text
  grows with it (`--large`, 0 to 1): a song 60 to 80px, a queue row 64 to 86px, the player's top 56 to 106px. The
  Library's keys go into a second row when their names need it, and from 1.25 on Explore's bar shows only the source in
  use, as it does beside the cover that stays.
- **The bottom** (`dock.ts` has the numbers). A glass pill, 274 × 60, 10px from the bottom, with three icons: Home,
  Explore, Library. Over it the small player: a 76px cover with a glass bar of the same height coming out of it, 10px
  from the sides, corners 14px. The cover's colours glow into the bar, less for a cover that is hard to read on
  (`glowFor`). Its lit upper edge is
  the progress.
- **Making room:** as the page scrolls down, the pill sinks and the cover crosses to the right, shrinks to 56px and
  takes the bar in. It ends as a record (or a sleeve) in a 5px glass rim with the progress as a ring, 26px from the
  right edge, because the phone takes swipes that start within some 30px of it as Back. Scrolling up and the top
  of a page bring everything back; at the end of a page it stays as it is. Half way it settles by itself.
- **Gestures:** on the cover that stays, right is next, left previous, down brings the tabs back, up or a tap opens the
  player. The small player swipes sideways the same way. A swipe across a tab's own page changes the tab, and the page
  beside comes along. Each has a key that does the same.
- **The player** grows out of the small one over the page and follows the finger (480ms open, 360ms closed), and goes
  back the same way, by its chevron or by Back. In it a finger that goes down pulls it closed, wherever it started; up
  brings the queue, sideways changes the track. Only a turn on the outer part of the cover is something else (its
  volume), and the queue and the lyrics: they scroll, and sideways goes from one to the other. Messages are at the top
  while the big cover is there or a sheet is open; over the queue they are right over its keys, so that the thumb reaches
  *Undo* and *Open*.
- **What is in it,** from the top: the chevron, where it plays over the quality line, ⋯; the cover; the title (25px) and the
  heart; the casting line; the seek line; shuffle, previous, play (72px), next, repeat; the error line; the tile *Up
  next*, *Lyrics* and the moon. All of it is drawn ahead of time, and rises 36px as the player opens, from the bottom up.
  The cover takes what the controls leave, so all of it fits a short phone. Where large text needs more than the screen,
  it scrolls, and the player is pulled by its header. On a phone on its side the cover is beside the controls.
- **Where it plays** is the player's top: the output's name (14px, 650) between its icon and a small chevron, with the
  quality under it, one key of at least 44px. It opens a sheet with two groups: *On the PC*, each output with the PC's own
  icon for it and a small line (what the system default is now, *Exclusive*, *Not connected* for the one in use, and *TIDAL Connect*, when
  the PC has players to offer. The one in use is in the accent with a check. Before one that would play louder than now a
  second sheet asks, in the PC's words, with one key: *Play at 100%*.
- **The sleep timer** is the moon at the bottom right of the player. While one runs, the moon is in the accent, 14px
  instead of 20, with what is left under it (11px, 700, tabular); the key keeps its size. Its sheet has 15, 30, 45 and
  60 minutes, *End of current track*, *Fade out now* and, while one runs, *Turn off*.
- **Sheets** (`Sheet.svelte`) come from the bottom, so their rows are near the thumb: a title with an optional small line,
  a text, a field for a name with its key beside it, then rows of 48px whose names may take two lines, in groups with a small heading where there are
  two kinds. One of several has a check at its end. The field's name is selected, ready to be typed over.
- **The cover** (`Record.svelte`): there is one, drawn over everything else of the player. It is the small player's at
  the bottom, grows into the big one, and parks at 52px over the queue. Its shape is the PC's (*Cover shape* of the PC's
  mode) or the one this phone holds in *Remote settings* (the ⋯ menu).
  - **Record:** grooves, light from two sides, a `--vinyl` label 24% wide with a `--quality-tier` ring. It turns once
    in 12s and runs out on pause. The light is two radial gradients: Chromium needs a quarter of a second for its first
    conic one, which was the moment the player opened.
  - **Sleeve:** upright; on pause it steps back to 94.5%.
  - **A new track:** the record rolls away (180ms) and the next one rolls in from the other side (360ms). A swipe takes
    it along with the finger. A key or the end of a track is the other way round: the next one comes from the right,
    the one before from the left. The small player's title goes the same way. A sleeve leans instead. It waits out of sight for the PC to name the track, at most 0.9s.
- **Seek line** (`SeekLine.svelte`, `wave.ts`): flat, 3.5px, with a knob. Under a finger it lifts by 15px and ripples
  evenly to both sides, with the time in a small plate above it; let go, it swings out (560ms). The PC hears the place
  when the finger lifts. At the right is the time that is left. Keys: arrows 5s, Home, End.
- **Layout:** mobile-first single column, 16px gutter (`--remote-gutter`), room for the bottom under the last row
  (`--remote-page-end`), safe-area insets respected; feeds render as horizontal shelves, track
  lists as 60px rows. Long lists load the next page as the end scrolls into view; a tapped
  row, Play, Shuffle and the three *all* rows of the ⋯ menu first load the rest of the list (Play and Shuffle
  are disabled and "Loading the whole list…" shows meanwhile). Unavailable TIDAL tracks are counted
  but never sent, so a list ends at its reported total, not at a page with no rows.
- **The top of a page that is not a tab** (`PageBar.svelte`): Back on a piece of glass, 52px, 8px from the top left. It
  stays while the page scrolls. Once the page's title has gone up under it, it stands in the middle of the top as plain
  text (16px, 700), over a shade of `--bg` that is dense down to the text and clear 26px below the glass.
- **A page's keys** (`KeyBar.svelte`) lie where the thumb is, not in the page: one glass bar in the place of Explore's
  search bar, 52px high, 10px over the small player, and 56px high beside the cover that stays while the page is
  scrolled. It is as wide as its keys (46px each) and ends at the right. From the left: ⋯, *Play* (accent, 42px), shuffle
  (*Radio* for an artist) and the search. The search opens to the left into a box as wide as the bar can be (260ms), and
  the other keys go left with it; where the box would have under 128px beside the cover (phones narrower than about
  380px) the first key goes out at the left. × closes it. The PC's own tracks have a heart between shuffle and the search:
  filled and in the accent, it leaves only the hearted ones, the last one first (*Only favorites · 43 tracks* under the
  title). Those five keys are 41px wide on a phone of 320px, the only ones under 44. In the Library the bar holds the two sources, the sort key and
  the search, and a swipe along it changes the source. Grids of 20 or more (mixes, a folder) have the search alone.
- **The head of a page** (`PageHead.svelte`), one of three:
  - *Cover:* the cover in the middle, 52% of the width and at most 216px, the title (26px), who it is by (accent links),
    a small line (year · count · length), then the heart. When the page is what plays, the cover steps to the left and
    its record comes half out of it, turning (12s), at rest on pause.
  - *Picture* (an artist): 330px from edge to edge, fading into the page under a 36px name.
  - *Plain* (a list without a cover): a 30px title at the left.

  ⋯ in the page's keys has the heart again, *Play next*, *Add all to queue* and *Add all to playlist*. *Play* pauses and goes
  on when the album, playlist or mix is what plays; on *Tracks* and *Recent* it always plays the list.
- **The tapped cover becomes the page's** (`coverFlight.ts`): it grows from its tile into the head (420ms) while the
  rest rises (280ms), and goes back to its tile on Back (340ms), if that is still on the screen. Until the PC answers the
  page shows what the tile showed. Without a cover to follow, or with reduced motion, the page fades in.
- **A song** (`TrackRow.svelte`): 60px from edge to edge, a 44px cover, ⋯. A tap plays it. Holding it (480ms) opens its
  menu, because the cover that stays can lie on its ⋯. Pulled to the right (84px, or quickly) it plays next: under it
  *Play next* shows on 15% accent, 30% once it counts, and the message offers *Undo* for 6s. The one that plays has an
  accent title and a small accent record over its cover, which turns while it sounds. Only an album's numbered rows show
  a duration.
- **Home:** the `monitor` sign, *OxiTide*, whether the PC is connected, and the gear (*Remote settings*); then the chips
  Home, For you and Mixes. Without TIDAL there are no chips, only the local mixes.
- **Explore:** browsing and search in one page. The bar (`SearchBar.svelte`) is a glass pill, 52px high, 10px over the
  small player; while the page is scrolled or someone types, it goes down beside the cover that stays, 56px high and 97px
  short of the right edge. At its left a well with TIDAL and Local; beside the cover it holds only the one in use, whose
  tap goes to the other. A swipe along the bar changes the source too, and the plate, the words and the page's content
  come from the finger's side. With one source there is no well. Tapped while empty it shows the last eight searches in a
  panel of the denser glass over it, each with ×.
  - **Results:** chips for the kinds there are (All, Tracks, Albums, Artists, Playlists), the best match (*Top result*) as a large row
    with its own Play, the first four songs and *See all tracks*, then a shelf per kind; one kind alone is a grid. When
    nothing is found, a key (*Look in your files*, *Look on TIDAL*) searches the other source. TIDAL's own correction, or the PC's, keeps its line.
- **Library:** three raised keys (86px, accent icon, the name in full, a small line that wraps): Tracks, Mixes, Recent; chips for
  Playlists, Albums, Artists; under them the shelf as a grid. OxiTide's own playlists come first among TIDAL's and are all
  there is on the Local side, with "OxiTide · 18 tracks" under the name. TIDAL and Local, the sort key and
  the search are in the page's keys at the bottom. The phone keeps the source, the chip and the sorting.
- **Explore's links:** rows of page links (genres, moods, decades) are the desktop's name tiles
  (`PageLinkGrid.svelte`), never cards, since TIDAL sends them without artwork. A tile opens its
  page under its own name (`remote/pages/TidalPage.svelte`); promotions that link out open in the
  phone's browser, and video pages are left out, as on the desktop.
- **List filter** (2026-11-18, issue #4): the search in a page's keys, once the list has 20 items (`FILTER_MIN`; shorter
  lists show none). While someone types, the list begins right under the page's top. Track lists (Playlist,
  Tracks, Mix, Album, Recent) match title or artist like the desktop filter,
  load the rest of the list first, and Play, Shuffle and the menu's *all* rows then act on the matches
  (Play queues matches, then the rest; Shuffle only the matches); album rows keep their track
  numbers. TIDAL's shelves in Library, its mixes and a folder (`TileGrid.svelte`) match the tile title and,
  for albums and mixes, the subtitle; Local's grids have no box, Explore searches them. A song's menu
  leads with **Play next** (`skip-forward`). Matching folds case, accents and punctuation on both
  sides (`lib/searchText.ts`, shared with the desktop's track and artist filters): "ac dc",
  "acdc" and "ac/dc" all find AC/DC, "beyonce" finds Beyoncé.
- **OxiTide's playlists** are a page like any other playlist: the cover head with the first song's cover, *OxiTide*,
  the count and the length. A song whose source is off, or whose drive is away, stays in its place at 50%, *Unavailable*.
  *Add to playlist* lists OxiTide's first and TIDAL's under their own headings; for a file there are only OxiTide's.
- **Queue and lyrics** come up inside the player: the cover parks small at the top with the title, play and next, and the
  two lie side by side under it, the queue at the left. A finger sideways anywhere on them takes the other one along
  (300ms after a tap), and only gives a little at either end; on the parked cover's row and the player's top it changes
  the track.
  - **The keys** lie over the lists' lower end, where the thumb is: *Queue* and *Lyrics* on a glass pill at the bottom
    right, 54px high, 10px from both edges, with the plate under the chosen word 4px from the pill on every side. At its
    left is a second pill of 46px keys for the queue, ⋯ and *Show current track*; in the lyrics it is gone. What has no
    room beside the words (German at 360px, large text) is in a row over them. They come up with the lists and do not
    fade, because glass in something that fades has nothing behind it. The lists end above them (`--keys`, measured) and
    go out under a shade of the room's colour (`--remote-shade`, from 94% at the bottom to clear 46px over the keys). It
    is no mask on the list: with one Firefox drew half as many frames while it scrolled.
  - ⋯ opens a sheet with *Save as playlist…* and *Clear what comes next*, which asks first. Taking a row out (×) offers
    *Undo* for 6s. The chevron, Back and a finger down on the parked cover go back to the cover first, and so does a new
    finger down on a list that is at its top.
  - The tile *Up next* says what the engine plays next, repeat included, or that the queue ends.
- **Lyrics:** when timed, the sung line is at full strength, a third of the way down, and the others at 43% (light 62%). A tap on
  a line plays from there. A finger that scrolls stops the following (one that goes sideways does not), and so do keys that go to a line, or
  the next line sung would take theirs off the screen. *Follow the song*, a raised key at the left of *Queue* and
  *Lyrics*, takes it up again.
- **Queue** (`remote/components/QueuePanel.svelte`): scrolls in a box of its own, and opens scrolled to the playing row (one row
  of context above it), and follows it to the next track only while that row was on screen, as
  the desktop rail does; a listener who scrolled away is left there. The playing row has a
  `--surface-2` wash (light: 9% accent), a 3px accent bar on its left edge, an accent title and the `disc-3` mark
  over its cover on a `--bg` scrim (turning in 60 steps a turn while the PC plays, still when
  paused or with reduced motion). Played rows fade to 63%, in the light to 76% (cover, text, time), as the
  desktop rail's do.
- **Volume** (`volumeTurn.ts`, `volume.svelte.ts`): a turn of the finger round the outer part of the cover (from 30% of
  its width out, and 24px beside it), either way and from anywhere; 62% of the cover's width along the turn is all of
  it. A quick finger swipes instead, unless the line is there. The line runs round the cover, open at the bottom: 1.5px
  for all of it, 3px in the accent for the level, with a knob; it thins out and goes a second after the finger. The
  number is on the record's label; a sleeve gets a label for it. A tap on the cover brings − and + (2% each) at the
  line's ends, and mute on the label, for 3.2s. The cover is a slider for the keyboard and a screen reader (arrows 5%).
  The first time the player opens, the line shows itself for a moment with a tip.
  While the PC's volume is fixed (exclusive output or ASIO, `volumeFixed`) nothing changes it: the label says `lock`
  and 100, the line is grey without a knob, and a message says why.
- **Touch:** every control is at least 44×44px (`--remote-touch`); presses scale to 0.92;
  row menus open a bottom sheet; queue reorder uses a drag handle (`touch-action: none`).
- **Icons:** the shared `Icon.svelte` (Lucide only, no glyphs). Covers load straight from
  `resources.tidal.com` (mix artwork from `images.tidal.com`); a missing cover shows the `music` icon on `--surface-2`.
  A Local cover (`local:<hash>`) loads from the PC's own `/api/art/<hash>?s=<size>` (behind the pairing
  cookie, same origin, so the page CSP is unchanged), at the same sizes as every other cover; a hash
  the PC does not know, or a drive that is away, shows the same `music` placeholder.
- **Local pages (V2 M5, v2.1):** they are TIDAL's pages with the PC's files in them. A source shows only while the PC
  says it is there (`get_sources`); without TIDAL a bare address opens Library. Library's local shelves are grids
  (140px min tiles, 16/12px gaps; artists are round) that load the next 60 as the end scrolls into view. An album is
  the cover head and numbered rows; an artist is the picture head, *Play* for all of it, and the albums; all tracks are
  a plain list. A track whose drive is away is the normal row
  at 50% opacity with "· Unavailable" after the artist, and Play and Add to queue leave it out.
  Songs, albums and artists have the same heart as TIDAL's; a song whose drive is away can be hearted and put in a
  playlist, but not played.
- **Motion:** page enter (8px up, 240ms) where no cover flies, the small player's bar sliding out of its cover at first sight, the record
  turning once in 12s and running out on pause, title fade per track, rows/tiles rise in with a short stagger (first 16 rows / 10 tiles), sheet rise,
  toast slide. What fades or rises while the player moves is a layer of its own for that long. Durations come from the `--dur-*` tokens or `remote/motion.ts`,
  so `prefers-reduced-motion` removes them.
- **Now-playing badge:** a TIDAL track's accent badge is its tier, with its detail beside it. A local
  file's accent badge is its format line, with no detail beside it (V2-D18).
- **Casting (T64, T66, §2.16):** while the PC casts, the player shows a device line above the seek line
  (12% accent wash, 45% accent border, `cast`, "Playing on <device>" in 600, a *Stop* pill) and the
  small player puts "Playing on <device>" in the accent in the artist's place. When the PC lists devices
  it may cast to, they are the second group of *Where it plays*, casting or not, each with `cast`: "Looking…" while the
  PC browses, then "Available" or "Not found" (disabled, 55%). While casting, the player's top names the device with
  `cast`; picking another moves playback there, and picking one of the PC's outputs brings it back. A cast's
  playback error has no *Retry*.