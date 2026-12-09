# Studio (formerly Instrument) — design file

Shared foundation: [../DESIGN.md](../DESIGN.md). Decision record:
`docs/superpowers/specs/2026-09-25-oxitide-2b-visual-mode-instrument-design.md`.
Renamed Studio in the UI (2026-10-23); the mode id stays `instrument` in config,
`data-mode` and code.

## 1. Personality

Quiet confidence, density, precision — the mastering desk, not the light show.
"Nothing moves unless you touched it." Instrument is **the same app with the atmosphere
dial at zero**: same layout, IA and components, effects off, nothing removed. It is the
Track 3 performance baseline and the natural home for reduced-motion users.

## 2. Tokens (deltas over Atmosphere)

| Token | Dark | Light |
|---|---|---|
| `--bg` | `#17120e` (unchanged) | `#f6f1ea` |
| Backdrop | flat room (no artwork) | flat paper |
| `--surface-1/2/3` | solid `#211b15` / `#262019` / `#2b241c` | `#fbf8f3` / `#f2ece3` / `#eae2d7` |
| `--surface-float` | `#2b241c` | `#fffdf9` |
| `--edge-lit` | flat 1px `--line` | same |
| `--glare-alpha` | .10 | .08 |
| `--player-veil` | `--surface-2` (opaque; no gradient needed) | same |
| `--glass-blur`, `--overlay-blur` | 0 | 0 |
| `--accent` | brand `#f7f3ee` warm white (Dynamic colour defaults to Full; shown when it is Off) | brand `#2a211a` warm ink |
| flags | backdrop art, glass blur, grain, disc spin, ambient motion: **off**; wave seek **on** (a static SVG revealed on hover, so it fits "moves only when touched") | same |

The Dark column is the **Warm** tone (the default). Cover shape starts on **Sleeve** the
first time Studio is opened (its disc would never spin); after that Studio keeps its own
choice like every per-mode look setting.

### 2.1 Tones (dark theme only)

`ui.instrument_tone` (Settings → Tone, shown in Studio) sets `data-tone` on `<html>`.
`modes.css` swaps the dark recipe for Neutral and Black; the light theme keeps its warm
paper whatever the tone. Layout, flags and everything else stay identical.

| Token | Warm | Neutral | Black (OLED) |
|---|---|---|---|
| `--bg` | `#17120e` | `#121212` | `#000000` |
| `--surface-1/2/3` | `#211b15` / `#262019` / `#2b241c` | `#1b1b1b` / `#202020` / `#262626` | `#0a0a0a` / `#121212` / `#1a1a1a` |
| `--surface-float` | `#2b241c` | `#262626` | `#161616` |
| `--player-veil-top` | `--surface-2` | `--surface-2` | `#000000` |
| `--surface-chrome` (sidebar, docked queue) | `--surface-1` | `--surface-1` | `#000000` (chrome and canvas are one black, parted by hairlines) |
| `--text` / `--text-muted` | `#f2ece6` / `#a99f94` | `#ededed` / `#a3a3a3` | `#ededed` / `#9e9e9e` |
| `--line` | `rgba(255,240,225,.10)` | `rgba(255,255,255,.10)` | `rgba(255,255,255,.11)` |
| brand accent / on-accent | `#f7f3ee` / `#17120e` | `#f2f2f2` / `#121212` | `#f2f2f2` / `#000000` |

## 3. Typography

UI font defaults to **Inter**; the user's Typeface pick always wins. Display text is the
same face at the shared display weight/tracking (see the root DESIGN.md §2.2).

**Source gate, onboarding and notices (V2 M4).** Studio keeps these still. The choice cards,
folder rows, inline sign-in panel and notice area take their look from the same tokens as the
rest of the app, so the dark tone shows through them. They add no motion of their own, and the
notice area has no glow. The one lit thing is the selected choice card, the state the user
just set.

## 4. Kept deliberately

Display type, disc spinner for loading, radii, icons, focus rings, badges, toasts,
menus, dialogs, layout and breakpoints (including the docked/floating panel styles for the
player bar and queue; the floating cards are opaque here), density, mini player, and the
player bar as a whole (64px cover, "From …" line, quality plate, floor light on hover — it answers the
pointer, so it fits "nothing moves unless you touched it").

## 5. Local library (V2 M4)

Studio keeps the Local pages on its dark tones. The unavailable pill and the folder rows take the
tone's `--line` and `--text-muted`, and the set-up entry takes the tone's accent. Nothing here reads
the tone itself: the rows read the same tokens as the TIDAL pages.

Studio's search scope keeps the dark tone, its sources in their own colours. The format line and
the Info panel's local rows read the same tokens. Nothing on the scope or the blocks reads the tone.

The sidebar's sources block (2026-12-09, revised 2026-12-10; foundation §2.17) reads the same
tokens.
- **Markers:** the record stays still (no ambient motion), the work ring is the tone's `--text`,
  and the dots take the shared state colours. Nothing shows at rest.
- **Track keys:** the track is the shared `--surface-sunken` well; the plate is `--surface-raised`.
  Neutral and Black lift the plate with a white wash (no warm tint), and on Black the well is true
  black with only its `--line` inset.
- **Arrange bar:** the tone's `--accent`.
- **Motion:** Studio keeps the block still (`navMotion` is off). Names jump to their new places,
  the opened name still holds its place on screen, pages appear in place, the plate and the page
  pill jump, a key's name and marker change at once, and a drag's dwell shows only the drop ring.
  Only the arrange rows still slide under a drag, since that motion is touched.

Sources and backups (V2 M4, T30): Studio's source cards, backup rows and state chip read the same
semantic tokens as the rest of the settings (`--surface-1`, `--line`, `--text-muted` and the state
tones), with no rule that depends on the tone. The restore dialog uses the shared modal.

OxiTide playlists (V2 M5, T35): the sidebar section, the playlist page and the picker's groups read
the same semantic tokens as the TIDAL pages (foundation §2.10), with no rule that depends on the
tone. The open playlist's tint, a drop target's ring and the playing mark take the tone's `--accent`;
the group labels and counts take its `--text-muted`.

Tag health (V2 M5, T40): the page, the sidebar entry's count and the fix dialog read the same
semantic tokens as the Local pages (foundation §2.13), with no rule that depends on the tone. The
open row's wash and the *Apply fix* button take the tone's `--accent`; the explanations, counts and
file lists take its `--text-muted`.

Casting (V2 M6b, T64): the player bar's cast chip, the marked quality plate, the output menus'
Connect section, the queue's "Not on …" label, the settings line, the quit dialog and the reattach
banner read the same semantic tokens (foundation §2.16), with no rule that depends on the tone. The
accent marks are the tone's `--accent`; the chip sits in the opaque bar's controls row, right of the
transport, and nothing in casting moves unless it is touched. The chip alone names the device; the
line under the artist stays "From …" (T66).

## 6. Performance role

Zero `backdrop-filter`, zero animated blur, zero colour tweening. Atmosphere's and Rack's
overheads are judged relative to Instrument.
