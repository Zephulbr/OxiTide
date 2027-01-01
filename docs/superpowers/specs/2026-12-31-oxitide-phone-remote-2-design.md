# Phone remote, second version (design)

- **Date:** 2026-12-31
- **Status:** settled with the owner over an interactive mock-up of six versions (2026-12-31). Being built: see the
  plan.
- **Owner:** V
- **Scope:** the phone page (`ui/src/remote/`), what the PC tells it and lets it do (`crates/oxitide-app/src/remote/`),
  and the sleep timer, which moves out of the desktop window. For 2.1.
- **Mock-up:** `ui/design/phone/reference-mockup.html` (one file, opens from disk, made-up music). It is the reference
  for how things look and move. Where it and this text differ, this text wins; the differences are in §7.
- **Builds on:** `2026-10-09-oxitide-track11-phone-remote-design.md` (RM-D1 to D13: the server, pairing, the allowlist,
  the event stream). All of it stays, except the parts of RM-D7 and its scope named in RM2-D26 and D27.
- **Plan:** `plans/2026-12-31-v2.1-phone-remote.md`

## 1. Problem

The look was fine; using it was not (owner):

- Now Playing is a page in the tab bar. On every other phone player it slides up over what you were doing.
- Two bars take 124 px at the bottom of every page, all the time.
- The same places are reachable twice: Explore is a chip on Home and a search page of its own, the queue was a tab and a
  button.
- The search box is at the top, where a thumb does not reach.
- It looks flatter than 2.0's keys and glass.
- The PC knows things the phone cannot use: local hearts, OxiTide's own playlists, the output, the sleep timer.

## 2. What the owner settled

Each row is the answer to that version of the mock-up. The sixth holds all of it.

| Version | Settled |
|---|---|
| 1 | All five features of §4 (RM2-D26 to D30). A native Android app after the redesign. No iOS app: the page works in its browser, and there is no Mac to build one on. The tabs become a floating glass pill, and the small player a bigger cover with a glass bar coming out of it. |
| 2 | Cover and bar have the same height, the right corners like the cover's left ones. Tabs and player get out of the way while scrolling. The seek line is flat and becomes a wave when pressed. The volume is hidden and lives on the cover. |
| 3 | The whole volume is one turn, not several. The cover's shape follows the PC, with an override on the phone. |
| 4 | While scrolling only the cover stays. Swipes on it: right = next, left = previous, down = tabs and player come back, up or a tap = Now Playing. Explore leaves Home and lives in the search page. The search bar sits right over the player, TIDAL / Local at its side, and a swipe on it switches between them. |
| 5 | The big cover swipes the same way round as the small one. The cover that stays is on the **right**, for one hand. The top bar is in **two pieces**. A swipe sideways changes between Home, Explore and Library. The other pages are good as they are. |

## 3. What the code says

Read on `release/2.x` at `154e510a`, 2026-12-31.

| # | Finding |
|---|---|
| F1 | **The sleep timer lives in the desktop's window** (`ui/src/lib/sleepTimer.svelte.ts`). The PC's core does not know it, so the phone cannot see or set it. It also ends when the page reloads, and it needs `set_position_feed_live` to work while the window is hidden. |
| F2 | **An exclusive output plays at 100 %.** Settings asks before that makes the music louder (`Settings.svelte`, `withVolumeWarning`). The PC's quality menu switches without asking (`PlayerBar.svelte`, `outputItems`). |
| F3 | **`queue_clear` also removes the track that is playing** and stops. The engine has no command that clears only what is next. |
| F4 | **`prev` starts the track over once it is 3 s in** (`PREV_RESTART_MS`). A swipe that shows the previous record coming in would then be wrong. |
| F5 | **State goes to the phone only on engine events.** A changed cover shape, output or timer would arrive with the next pause or volume step. |
| F6 | **15 of the 76 allowed methods are not used by the page.** Among them everything for local search, local hearts and OxiTide playlists (`search_source`, `set_favorite`, `get_favorite_refs`, `library_tracks`, `oxitide_playlists`, `oxitide_playlist`, `oxitide_playlist_add`). |
| F7 | **The cover's brightness is already known.** `analyze_cover` returns `backdrop` and `ceiling_l`. The page cannot read a TIDAL cover's pixels itself (another origin). (Phase 5: `ceiling_l` is measured through the room's veil, not the cover's own; `tones.ts` takes the veil off.) |
| F8 | **The document scrolls, not a box inside it.** That is why Firefox's address bar hides. The mock-up scrolls inside boxes, so it proves nothing about this. |
| F9 | **The mock-up is dark only.** The page follows the phone's light or dark setting. |
| F10 | **2.0's depth tokens are there for the phone** (`--surface-key`, `--shadow-raised`, `--well-deep`, `--glass-fill`, `--shadow-glass`): it loads the same `tokens.css`, `modes.css` and `themes.css`. |
| F11 | **Three 1.x fixes are not in 2.x yet** (#138): long playlists, Explore's genres and moods, Now Playing's height. The redesign starts from them. |

From sources, not tried on the owner's phone:

- **The keyboard covers a bar at the bottom.** Browsers shrink only the visual viewport when it opens.
  `interactive-widget=resizes-content` in the viewport tag changes that in Chrome and Firefox; Safari does not have it
  ([MDN](https://developer.mozilla.org/en-US/docs/Web/HTML/Guides/Viewport_meta_element),
  [Chrome](https://developer.chrome.com/blog/viewport-resize-behavior),
  [Firefox](https://bugzilla.mozilla.org/show_bug.cgi?id=1831649),
  [WebKit](https://bugs.webkit.org/show_bug.cgi?id=259770)). Which Firefox for Android has it is not confirmed.
- **Android takes a swipe that starts at the screen's edge as Back.** A page cannot switch that off; an app can.

## 4. Decisions

### Release and ground

| # | Decision |
|---|---|
| RM2-D1 | **It is 2.1.** Branch `v2.1/phone-remote` from `release/2.x`. Its PR is merged after `v2.0.0` is tagged, like Glass (P-1). 1.x gets fixes only. |
| RM2-D2 | **The same server, pairing and technology.** Paired phones stay paired. The wire only gains fields and methods. |
| RM2-D3 | **The phone keeps its own look** (Glass P-8): Atmosphere's tokens and Dynamic color, with 2.0's depth rule (DESIGN.md §2.19): what you press is a raised key, what you type into or slide along is a well, the plate is what is chosen. The phone's glass recipe lives in `remote.css`. Glass on the PC does not change it. |

### Getting around

| # | Decision |
|---|---|
| RM2-D4 | **Three tabs: Home, Explore, Library,** in a floating glass pill with icons only. Each icon has its name for screen readers. Now Playing and the queue are no longer tabs. |
| RM2-D5 | **Each tab keeps its page and its place.** All three stay loaded, so changing is instant. A tab loads again when it is opened more than 30 minutes after it loaded, when the PC's sources change, and on *Try again*. |
| RM2-D6 | **A swipe sideways changes the tab,** on the three tabs' own pages only. The page beside comes along with the finger, and the pill's plate and Explore's search bar follow. Shelves and chips scroll themselves. At either end the page only gives a little. |
| RM2-D7 | **Back closes one layer at a time:** the keyboard, a sheet, the queue or lyrics, the player, then the page. Pages keep their addresses (`#/album/…`), so a reload stays where it was. The old `#/now` opens the player and `#/queue` the player with the queue. A new pairing and a bare address open Home. |
| RM2-D8 | **A page's top is Back on a piece of glass, and its title:** plain text in the middle, once the big one has scrolled away. What a page has to press is at the bottom (RM2-D34). Until the owner's third try the top had a second piece at the right, with ⋯ and then Play. |
| RM2-D9 | **The cover you tap becomes the page's cover,** and goes back to its place on Back. Where there is no cover to follow, the page fades in. |

### The bottom

| # | Decision |
|---|---|
| RM2-D10 | **The small player** is a 76 px cover with a glass bar of the same height coming out of it to the right: title, artist, Play and Next. Its lit top edge is the progress. While the PC casts, the artist's line says where it plays, as today. |
| RM2-D11 | **It makes room as you scroll down,** with the finger: the tabs sink, the cover crosses to the right and takes the glass in. A small scroll up or the top of the page brings it back. At the end of a page it stays as it is; until the owner's look at phases 5 and 6 it came back there. Let go half way and it settles by itself. |
| RM2-D12 | **What stays is the cover alone,** at the bottom right: a small record that turns while music plays, or a square sleeve (RM2-D17), with the progress as a ring. |
| RM2-D13 | **Swipes on the cover that stays:** right = next, left = previous, down = tabs and player return with the finger, up or a tap = the player. The full small player swipes sideways the same way. A skip shows its icon on the cover and the new track's name in a short message. |
| RM2-D14 | **A swipe back always goes to the previous track,** because it shows it coming. It uses `queue_jump` to the row before, not `prev`. On the first track it springs back. The ⏮ key keeps the PC's rule (over 3 s it starts the track again). |
| RM2-D15 | **Holding a song opens its ⋯ menu.** The cover at the right can lie on a row's ⋯. |

### The player

| # | Decision |
|---|---|
| RM2-D16 | **It slides up over the page** and follows the finger, up from the small player and down again. The small cover grows into the big one. A finger down from anywhere closes it, the cover and the seek line included; only a turn on the cover's outer part is the volume, and the queue and the lyrics scroll (owner, after the first try; from their top they go down, RM2-D37). A chevron and Back close it too, the queue or the lyrics first when they are up. |
| RM2-D17 | **The cover is the PC's:** a record that turns, or the sleeve. The PC tells the phone its current mode's *Cover shape*. *Remote settings* in the player's ⋯ menu can hold it: Same as the PC, Disc, Sleeve. That choice stays on the phone. |
| RM2-D18 | **Volume is a turn on the cover.** Turning a finger round the outer part of it changes the level; 62 % of the cover's width is all of it. A thin line shows the level only then, and the number is on the record's label. A quick finger there is a swipe, not a turn. A tap shows − and + (2 % each) and mute; arrow keys step 5 %. The first time, the line shows itself with a tip. At a fixed volume it says so and does nothing. |
| RM2-D19 | **A swipe on the big cover** changes the track: right = next, left = previous (RM2-D14). The record leaves and the next one follows from the other side. A key is the other way round, since no finger takes the record along: ⏭, and a track that ends by itself, bring the next one in from the right, ⏮ the one before from the left (owner, 2026-12-31). Who goes on and at once back gets the side of the newest step. |
| RM2-D20 | **The seek line is flat** and becomes a wave under the finger, with the time above it. The PC hears the new position when the finger lifts. |
| RM2-D21 | **The queue and the lyrics open inside the player.** The cover parks small at the top, with its controls, and the list takes the rest. A tile under the main controls shows what is next and opens the queue. How to go from one to the other is RM2-D36. |
| RM2-D36 | **The queue and the lyrics lie side by side** (owner, after the look at phases 5 and 6). A swipe sideways anywhere on them goes from one to the other, with the finger. The parked cover, its keys and the player's top still skip songs. *Queue / Lyrics* is at the bottom right, under the thumb, and at its left is what belongs to the one that shows: ⋯ and *Show current track*, or *Follow the song*. The list fades out under them. A row goes by its ×: pulling it to the left, as in the mock-up, was never built and would be in this swipe's way. |
| RM2-D37 | **From the top of the queue or the lyrics, a finger down brings the cover back** (owner, 2027-01-01). Only a new finger does: one that scrolls up and arrives there stops there. Everywhere else in the list up and down scrolls, and sideways is RM2-D36. |
| RM2-D22 | **Nothing the page does today is lost:** heart, shuffle, repeat, quality, bit-perfect and DSP badges, the casting line and *Stop*, the error line and *Retry*, dragging and jumping in the queue, Autoplay's label. |

### Pages

| # | Decision |
|---|---|
| RM2-D23 | **Home** has the chips Home, For you and Mixes. Explore is gone from it. Without TIDAL both are empty: then Home shows the local mixes, and a bare address opens Library (owner). |
| RM2-D24 | **Explore is browsing and search in one.** A glass search bar floats right over the small player, with TIDAL / Local at its left. A swipe on it switches the source; when typing or scrolled it shrinks to one row beside the cover and shows only the source in use. Above it, when empty, the last eight searches, kept on the phone and removable. With one source there is no switch. Results: the best match, then songs, albums, artists, playlists, with chips to see one kind. |
| RM2-D25 | **Library** has three keys (Tracks, Mixes, and Recent for TIDAL), chips for Playlists, Albums and Artists, and, at the bottom (RM2-D34), TIDAL / Local (when both are there), a sort key and a search. |
| RM2-D34 | **What a page has to press is where the thumb is** (owner, after the third try). One glass bar in the place of Explore's search bar: over the small player, and beside the cover that stays while the page is scrolled. From the left ⋯, Play / Pause, Shuffle, Search; the search opens into a box and the others go to the left. Only Back and the title stay on top. The same rule moves the Library's switch, sort key and search down, and the search of long grids. The heart stays under the title and is also in ⋯. |

### Features

| # | Decision |
|---|---|
| RM2-D26 | **Local music.** Search in Local, all local tracks with a key for only the hearted ones (*Only favorites*, a heart in the page's keys at the bottom since RM2-D34; it was a chip at the top), hearts on local tracks, albums and artists, and OxiTide playlists: open, play, and add to them. OxiTide's playlists are in the Library's playlists on both sides, since they hold songs from both. *Add to playlist* lists TIDAL's and OxiTide's; a local track gets only OxiTide's. Creating (other than RM2-D29), renaming and deleting playlists stay on the PC. |
| RM2-D27 | **Where it plays.** The player's top says it, and a tap lists the PC's outputs and, below, the TIDAL Connect players it knows. This takes back one part of RM-D7: a phone may now pick **which** output plays. Modes, names, hidden devices and every other setting stay on the PC. While the PC casts, picking an output brings the music back to the PC, as there. Before an output that would play louder than now, the phone asks, by the PC's own rule and setting (F2). The PC's quality menu asks the same from then on (owner). |
| RM2-D28 | **One sleep timer,** shared by the PC and every phone. It moves into the PC's core (F1). The phone offers 15, 30, 45 and 60 minutes, the end of the track, *Fade out now* (what the moon does today) and, when one runs, *Turn off*. The PC keeps its menu, own minutes included. A restart still ends it. |
| RM2-D29 | **The queue forgives.** Removing a row and *Play next* for one song offer *Undo*. *Clear* removes what comes next, asks first, and the music plays on; with Autoplay on, its suggestions follow, as at the end of any queue. *Save as playlist* makes an OxiTide playlist from the whole queue, as on the PC. |
| RM2-D30 | **A tapped lyric line jumps there,** when the lyrics are timed. Scrolling the lyrics stops them from following; a key brings them back. |

### For everyone

| # | Decision |
|---|---|
| RM2-D31 | **Every gesture has a key.** Next, previous, volume, tabs, ⋯ and close can all be pressed. The cover's volume and the seek line are sliders for a keyboard and a screen reader. When the focus reaches the bottom, it comes back. It goes into what opens and back to what opened it, with a ring only after keys. |
| RM2-D32 | **Reduced motion:** the record does not turn, nothing travels or grows, the bottom goes and comes in one step. Contrast themes and browsers without blur get an opaque fill. With texts twice as large (Android's own setting) nothing runs into something else. |
| RM2-D33 | **The light look is tuned with the owner** in a phase of its own (F9), in the real page, on the phone. Until then the light theme is readable but not finished. Every text is measured over a colourful, a white, a pale and a black cover, in both looks (`contrast.mjs`): in the dark that holds a pale cover down behind the pages. Tuned 2026-12-31: clear glass, keys of glass, strong colour, deep shadows (`DESIGN.md` §4 has the numbers). |
| RM2-D35 | **Light, dark, or the phone's own,** in *Remote settings*: Same as the phone (the default), Light, Dark (owner, after tuning the light look: with a phone set to dark it would never be seen). That choice stays on the phone. |

## 5. Measures

CSS px, from the mock-up as the owner tried it. They go in one place, as tokens in `remote.css` and constants beside the
gesture code.

**Sizes**

| What | Size |
|---|---|
| Tab pill | 274 × 60, 10 from the bottom |
| Small player | cover 76 × 76, bar 76 high, corners 14, 10 from the sides |
| Cover that stays | 56, in a 5 rim (66 in all), the rim 10 from the bottom, the cover 26 from the right (tried on the phone, §10) |
| Search bar | 52 high, 10 over the player; at the bottom 56 high, and 97 are free at its right for the cover that stays |
| Back on a page | 52, 8 from the top and 10 from the left |
| A page's keys | the search bar's place and height; 46 a key, ending at the right; opened, as wide as the search bar |
| *Queue / Lyrics* and the keys beside it | 54 high, 10 from the bottom and the right; the plate 4 from every side |
| Side margin of a page | 16 |

**Gestures.** A finger decides after 8 px, for the longer direction. "Quick" is the speed over the last 100 ms.

| Gesture | Goes through at | Or quick |
|---|---|---|
| Scroll puts the bottom away | 120 of travel | |
| Cover that stays: next / previous | 12 / 20 (after the first 8; there is little room to the edge) | 0.35 px/ms and 8 |
| Cover that stays: down | 14 back, 46 is all of it | 0.3 px/ms |
| Small player: next / previous | 44 | 0.45 px/ms and 20 |
| Big cover: next / previous | 80 | 0.45 px/ms and 20 |
| Player up / down, queue up / down | half way | 0.35 px/ms |
| Tab to tab, the queue to the lyrics | 28 % of the width | 0.35 px/ms and 24 |
| Search bar: source | 44 | 0.4 px/ms and 14 |
| Song pulled right: play next | 84 | 0.5 px/ms and 40 |
| Hold a song | 480 ms | |

**Who gets the finger,** when two could: a control under it, then a shelf or chips that scroll sideways, then a song
pulled right, then the page. Up and down is always the page's, but for a list in the player that is at its top (RM2-D37).

## 6. What changes on the PC

**State.** `RemoteState` gains, all optional for the page:

```
coverShape: "disc" | "sleeve"
output:     { name: string | null, exclusive: boolean }     // null = the system default
sleep:      { mode: "off" | "duration" | "endOfTrack", minutes: number | null, leftMs: number | null }
```

`leftMs` is counted down on the phone from when it arrives, so the two clocks never have to agree. They reach the hub
through `RemoteSession`, like `cast_available`. `Hub::notify_state` sends a fresh state when one of them changes (F5),
under the same limit of ten a second, and does nothing without a phone.

**Methods**

| Method | | What it does |
|---|---|---|
| `queue_insert` | exists; becomes allowed | *Undo* of a removal. `queue_add`'s guards on what it carries. |
| `queue_clear_next` | new, phone only | Removes what comes after the playing track. A new engine command, `ClearNext`. |
| `remote_save_queue` | new, phone only | `{ name }`. Takes the queue from the engine, as `queue_jump` does, so the phone never uploads it, and creates the OxiTide playlist. |
| `remote_outputs` | new, phone only | The outputs to choose from: id, name, kind, selected, exclusive. Connected and not hidden, plus the selected one. Starts no capability check. |
| `remote_set_output` | new, phone only | `{ id, fullVolume }`. Refuses an id that is not on that list (`forbidden`). Refuses with `louder` when the switch would raise the volume, the PC's warning is on and `fullVolume` is not set. Then runs `set_output_device` on the main thread, where config is written. |
| `set_sleep_timer` | new, both | `{ minutes }`, `{ endOfTrack }` or off. `get_sleep_timer` and the event `sleep_timer` are the PC's. |

`fade_and_pause` stays. The generic methods of F6 are only used, not changed.

**A song that cannot play is passed over the way one was going** (owner, 2027-01-01). After ⏮, or the jump to the row
before that a swipe back sends, the engine now goes on towards the start, and back to the song the step left when none
before it plays. It went forward whatever one had pressed: the phone rolled the record in from the wrong side, and no
song before such a one could be reached, on the PC neither.

**The sleep timer** is `sleep_timer.rs`: the state, a wall clock for minutes, and a listener on the engine's events
(`engine_events::Relay`) for the end of the track, with today's rules (`endOfTrackDue`, the crossfade's lead, off when
the queue is over). `sleepTimer.svelte.ts` keeps its interface and shows what the core says, so `SleepTimerControl`
does not change. `set_position_feed_live` stays for updates that wait for the end of a track.

**Nothing is added to `config.toml`.** The phone's own choices (cover shape, last searches, hints seen) are in its
browser.

## 7. Where the mock-up and the page differ

| In the mock-up | In the page | Why |
|---|---|---|
| Boxes scroll | The document scrolls | The address bar hides (F8) |
| *Clear* offers Undo | It asks first | Undo would mean sending back up to 5,000 rows |
| *Undo* after everything | After a removal, and *Play next* of one song | Same |
| No *Fade out now* | In the sleep sheet | The moon does it today |
| Library's local Tracks are the hearted ones | All of them, with a *Hearted* chip | Local music is mostly not hearted |
| ⏮ and ⏭ show the skip and end at the queue's end | They ask the PC, which knows better there | RM2-D14, Autoplay |
| The queue starts at the next song | It keeps its played rows, faded | As today; a swipe back shows where it goes |
| Home says the PC's name | It says *OxiTide* and whether it is connected | The page is not told the name |
| Every song shows its length | Only an album's numbered rows do | Room for the title; the queue and the player show it too |
| Play on *Tracks* and *Recent* turns into Pause | It always plays the list | They hold most of what plays from elsewhere, so it would say Pause nearly always |
| TIDAL and Local each have their last searches | One list for both | What one lacks is looked for in the other |
| Play, Shuffle, ⋯ and the filter are in the page, the top bar has two pieces | They are in one bar at the bottom | RM2-D34 |
| The bottom comes back at the end of a page | It stays as it is | RM2-D11 |
| *Queue / Lyrics* is over the list, and a queue row pulled left goes | It is at the bottom right; a swipe to the left goes to the lyrics, × removes a row | RM2-D36 |
| Dark only | Dark and light, with a choice in *Remote settings* | RM2-D33, D35 |
| Dark | Dark and light | F9 |
| English, written in it | `t()`, in every language | |

## 8. Performance

- **PC:** without a phone nothing runs, as before. With one, a state costs one more read of the config and the timer.
  Changing tabs asks the PC for less than today, since the pages stay loaded.
- **Phone:** while a finger moves, only `transform`, `opacity` and `clip-path` change, except that the small player's
  glass also changes its size while the bottom makes room. At most three blurred surfaces lie over a scrolling page (the tabs, the search bar or a page's keys, and the small player), and Back at the top of a page that is not a tab. Over the queue there are two (its keys). The page under the open player is not drawn, and shelves off the screen are skipped
  (`content-visibility`). The record stops when paused, hidden or covered.
- The room behind the pages is blurred once per cover, on a small canvas, not in every frame, and stops drifting while
  something scrolls. `pc.mjs --measure` counts a phone's frames, with one part of the page off at a time.
- The owner's phone is the judge of smoothness; headless browsers show no blur. The mock-up scrolled smoothly on it
  with its glass on (owner, version 3).

## 9. Checks

- **Rust:** the allowlist test classifies the new methods; an output that is not on the list, hidden or gone is refused;
  `louder` in all its cases; the sleep timer's old tests ported, plus two phones and the PC setting it; `ClearNext` with
  shuffle, repeat, crossfade and Autoplay; a state is sent for each of the three changes and none without a phone.
- **Page:** the gesture rules, the layers and the volume as pure functions with the numbers of §5; component tests for
  the dock, the player, the sheets and *Undo*.
- **A real browser:** a script drives the built page in Chromium and Firefox with touch, against a stand-in PC, through
  every gesture at 320, 360, 385 and 412 px wide, and measures contrast over dark, white and colourful covers. Run by
  hand, not in CI.
- **The owner's phone,** at the end of every phase.

## 10. Risks

The first three were tried on the owner's phone on 2026-12-31 (`plans/notes/2026-12-31-v2.1-phone-shell-spike.md`).

- **Three pages beside each other in a document that scrolls** (RM2-D5, D6, F8). Settled: smooth, each page at its own
  place, and the address bar hides.
- **Android's Back at the edge.** Settled: it takes swipes that start within about 30 px of the edge. The cover was 10
  px from it and lost three of five; at 26 px it lost none. Another phone may have a wider strip.
- **The keyboard** in Firefox. Settled: `interactive-widget` works there. Safari does not have it.
- **Back in Firefox loaded the page again,** once, on the test page, after the player was opened by a swipe. Not seen
  in Firefox on a PC, nor reported from the owner's try of phase 1.
- **A swipe in Chromium swallows the next taps.** It starts a scroll of its own after a quick swipe, even where
  `touch-action` forbids it, and drops every tap until that ends, up to a second later. Settled: there the page refuses
  the touch once it has taken the finger (`drags.ts`). Firefox does not do it and is spared the cost, but while the queue
  or the lyrics are at their top, where it would scroll with the finger that pulls them down (RM2-D37).
- **A gesture taken for another.** §5's order is tested, and every gesture has *Undo* or an easy way back.
- **The sleep timer moves under the desktop's feet.** Its behaviour there must not change; its tests move with it.
- **Glass and `release/2.x` move too.** Shared files are few: `tokens.css`, `DESIGN.md`, `events.rs`, `rpc.rs`.
- **iOS** is not tested here. Safari's own swipe from the edge goes back, which may meet the swipe between tabs.

## 11. Out of scope

The Android app (its own spec, after this: notification controls, hardware volume keys, the screen staying on, and
keeping Back off the edge), an iOS app, Save for Later, a guest mode, pasting a TIDAL link, matching the PC's mode,
playing on the phone, editing playlists, HTTPS.

## 12. Answered (owner, 2026-12-31)

1. **The PC's quality menu asks before an exclusive output too** (F2), by the same rule and setting as Settings. It
   goes in with RM2-D27.
2. **Without TIDAL the page opens on Library,** and Home shows the local mixes (RM2-D23).
