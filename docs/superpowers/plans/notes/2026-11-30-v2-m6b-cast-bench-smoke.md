# V2 M6b smoke checklist: casting on the owner's bench (TIDAL Connect)

- **Date:** 2026-11-30
- **Status:** Open (owner). Windows only. Needs the real app, a person, the PC, the WiiM, the paired phone and a
  TIDAL account. The automated gates ran on every task (the plan's "As landed" notes) and S18 measures a cast
  against a fake device (`docs/agents/perf.md`), but no T62–T66 code has cast to a real device yet. The tester's
  own run on a device the owner does not have is `2026-11-30-v2-m6b-cast-device-smoke.md`.
- **Plan:** `2026-11-28-v2-m6b-connect.md` (T57, T58, T62–T66; T65b). Spec:
  `2026-11-25-oxitide-tidal-connect-design.md` (TC-D1–TC-D13, §5–§8).

Run the preview build of the integration branch (`npm --prefix ui run app:dev`, or the `app:build` installer). It
is **OxiTide Preview**, with its own data folder (`%APPDATA%\OxiTide Preview`). The cast log is on by default in a
preview (Settings → Playback → TIDAL Connect, *Keep a cast log*); it is
`%APPDATA%\OxiTide Preview\logs\oxitide-preview-cast.jsonl` (Settings → *Open logs folder*). Keep it: it is this
smoke's evidence, with *Copy cast report*'s text. Tick each item with one line on what was exercised (`AGENTS.md`,
Workflow); a failure gets a line and a follow-up, not a tick.

You need: the WiiM on the same network as the PC, powered and idle; the phone remote paired; a queue that mixes
TIDAL tracks with a few Local ones; **a second Connect device** for the switch items (§5): a second hardware
device, or the bench receiver (TIDAL desktop's `tidal_connect_application.exe` with the probe's `bench-host`, as
in the spike note's §Bench) if it shows in the device list. With only one device, write "not run: one device" on
those items.

## 1. First run, discovery and the device list (T57, T58, T64)

- [ ] Fresh preview data folder (or *Show Connect devices* never turned on): the player bar's quality menu shows
      the TIDAL Connect section as one line, "TIDAL Connect devices are hidden.", with *Show Connect devices*;
      no Windows Firewall prompt has appeared yet (nothing opened a socket).
- [ ] Turn it on from the menu: the menu stays open, "Looking for devices…", and the line "Allow OxiTide on private
      networks if Windows asks." shows. Windows asks about the firewall now (or not at all): choose *Private
      networks*. Write down whether it asked. The WiiM appears within about 5 s.
- [ ] Close the menu while it looks, open it again: a new browse starts (no stale list); Settings → Playback →
      Output shows the same section.
- [ ] After the first cast (§2) the WiiM is a known device: the next time the menu opens it shows at once as
      "Looking…", then turns into a normal row when found. Unplug or power the WiiM off and open the menu: after
      about 5 s the row reads "Not found" with *Search again*. The firewall line no longer shows (a device is known).
- [ ] Settings → Playback → TIDAL Connect lists the WiiM under the known devices; *Forget* removes it (the menu
      goes back to browsing only). Cast once more so it is known again.
- [ ] Disabled reasons: signed out, a row reads "Sign in to TIDAL"; with a queue of Local tracks only, "This queue
      has no TIDAL tracks". Neither row casts.

## 2. Casting (T63, T64, T66)

- [ ] Playing on the PC, cast to the WiiM **from the quality menu**: the row shows "Connecting…", the WiiM starts
      at the same track and about the same position, the PC goes quiet without a gap of music on both. The strip
      above the player bar reads "Playing on WiiM …" with *Stop*; the quality plate carries the cast mark.
- [ ] Paused on the PC, cast **from Settings → Playback → Output**: the WiiM loads the track at the paused
      position and stays paused.
- [ ] A queue with Local tracks: a notice says how many Local tracks won't play on the WiiM; Local rows in the
      queue read "Not on WiiM …"; the WiiM skips them.
- [ ] While casting: "Not applied while casting" beside EQ, crossfade, AutoMix and ReplayGain in Settings (and on
      the rack's amp and EQ); the quality tiers are disabled in the quality menu, which explains that the device
      streams from TIDAL itself.
- [ ] The casting views in each mode, on screen (T64, T66's trim: the device is named once): **Atmosphere** and
      **Instrument**: the strip, the player bar's third line unchanged from not casting, Now Playing's badge (the
      cast mark and tier), the mini player's pill; **Rack**: the display line with its *Stop* key and the CAST lamp,
      the info window's Quality row (the tier) and the Output lamp "TIDAL Connect" with the device in its tooltip.
      Note any view that names the device twice or not at all. The bar is taller while the strip shows; the docked
      queue's peek still lines up.

## 3. Transport and volume

- [ ] From the desktop: pause, play, next, previous, a seek on the progress bar, a click on another queue row, repeat
      one / all / off: the WiiM follows each within about a second, and the PC's position and state follow the
      WiiM.
- [ ] Volume from the desktop slider: the WiiM's level changes (it does not echo it back, so the slider must not
      jump). The PC's own saved volume is unchanged after the cast (check after §7's stop: the PC plays at its old
      level).
- [ ] **Media keys** (keyboard play/pause, next, previous), the **taskbar** thumbnail buttons, the **global hotkeys**
      (if bound; volume up/down steps the WiiM and is not saved as the PC's): each reaches the WiiM.
- [ ] **The phone**: Now Playing shows the WiiM's name on its device line; play/pause, next, previous, seek and
      volume from the phone reach the WiiM.
- [ ] **Previous past and before 3 s** (T66): on the WiiM, Previous after 3 s restarts the track, within the first
      3 s it goes to the previous track. **On the PC** (not casting), the same from the player bar, from the media
      key and from the taskbar's previous button.
- [ ] Edits while casting: *Play next*, *Add to queue*, remove a row, drag a row to another place, clear the rest of
      the queue: the WiiM's next track follows each edit (skip to check). A long queue (an album list of a few
      hundred tracks) casts and edits without stalls.

## 4. The phone starts and stops a cast (TC-D12)

- [ ] On the phone, *Play on* lists the known devices (found / not found after a short look) and is hidden while
      *Show Connect devices* is off or nothing is known. *Play on* → WiiM casts; the desktop shows the strip.
- [ ] *Stop* on the phone's device line stops the cast; the PC holds the queue paused at the WiiM's track and
      position. The phone cannot add a new device (only known ones are listed).

## 5. Moving playback (T66)

- [ ] **A switch, playing:** casting to the WiiM and playing, pick the second device: the WiiM stops, the second
      device starts at the same track and about the same position, **playing**; the PC plays nothing in between.
      The cast log's stop line says `switched`.
- [ ] **A switch, paused:** the same while paused: the second device loads paused.
- [ ] While a cast connects, the other device rows are held back ("Wait until … has connected").
- [ ] **A PC output picked while casting, playing:** in the quality menu (or Settings → Output) pick a PC output
      (the current one too): the cast stops and the PC plays on from the WiiM's point. **Paused:** the PC stays
      paused there. The cast log's stop line says `to_pc`.

## 6. The device ends it (T63, T66)

- [ ] **A stop pressed at the WiiM** (its app or its remote; stop, not pause): the desktop shows "Casting to WiiM …
      ended on the device. Playback is paused on this computer."; the phone shows its notice; the PC holds the queue
      paused at that point. Copy the cast log's `cast_stopped` line: what does `suspended` read?
- [ ] **Another app takes the WiiM over** (TIDAL's own app on the phone, or Spotify Connect / AirPlay to it): the
      same notice. What does `suspended` read this time? If the two differ, write both values here: they decide
      whether the two cases can get their own words.
- [ ] **A network drop:** pull the PC's network (or turn Wi-Fi off) for about 10 s while casting: the strip reads
      "Reconnecting to WiiM…"; back within the reconnects, the cast carries on (the log shows `socket_lost`, then
      `reconnect` with `ok`). For a minute or more: "Lost connection to WiiM. Playback is paused on this computer.",
      and the PC holds the queue at the last known point. (`scripts/smoke/` has the network toggle.)
- [ ] The WiiM powered off while casting: the same lost notice after the reconnects.

## 7. Quit, leave and the next start (TC-D3, TC-D10, TC-D11)

- [ ] *When I quit while casting* = *Ask*: the tray's Quit shows the window and "Quit while casting?" with *Stop
      playback on WiiM* focused, *Leave it playing* ("It may stop after a while"), *Cancel* and "Don't ask again".
      *Cancel* stays and casting goes on.
- [ ] *Stop playback on WiiM*: the WiiM stops within a second and the app quits; the cast log has the stop.
- [ ] Cast again and quit with *Leave it playing*: the app quits, the WiiM keeps playing. Start the app again
      within a few minutes: "Still playing on WiiM?" with *Reconnect* / *Stop it*. *Reconnect*: the app follows the
      WiiM's track and position without restarting it (the rejoin, T63's "needs a real run"). Write down how long
      the WiiM had played on its own.
- [ ] Again with *Leave it playing*, then *Stop it* at the next start: the WiiM stops; no banner the start after.
- [ ] Again, but stop the WiiM yourself before starting the app: no banner (or it says the device stopped); the
      cast log's `reattach` line says what it found.
- [ ] "Don't ask again" with *Stop* (then with *Leave*): the setting changes and the next quit does not ask.
- [ ] A **window close** with close-to-tray **off** goes through the same choice as the tray's Quit; with *Leave*,
      the app exits cleanly and the tray icon goes away (T63's "needs a real run").
- [ ] **Windows sign-out or shutdown while casting** (OS shutdown or log-off): after signing back in, the WiiM has
      stopped (or the next start offers to reconnect if it did not); the cast log shows an `exit` stop. This is
      whether `RunEvent::Exit` runs on Windows' log-off (T63's "needs a real run").
- [ ] **Sign out of TIDAL while casting**: the cast stops first, then the sign-out; the WiiM stops.

## 8. The cast report

- [ ] Settings → Playback → TIDAL Connect → *Copy cast report*: "Cast report copied"; the text lists the app
      version, identity, Windows version, a count per kind and the events. Search it and the `.jsonl` for the
      account's user id, the access token's first characters, any queue id and the WiiM's IP address: none
      appears. Paste the report below.

## 9. Open points this run answers (from T62's "Unverified on a device")

Write what was seen; none of these blocks the tick of the items above.

- [ ] The end of the queue with repeat off: the last track plays out and the app shows the queue ended (paused at
      the end), not an error. What did the cast log show at the end?
- [ ] Removing the WiiM's current track from the queue: what the WiiM does (the app selects the engine's current
      one).
- [ ] *Play next* at the front and moving a row to the very top (the queue API's `prepend` and a move with no
      anchor): the WiiM plays them in the new order.
- [ ] Mute on the WiiM itself: noted in the log, no change to the slider.

## Results

(Fill in: date, build and commit, WiiM firmware, second device, which items passed, the `suspended` values, the
firewall prompt, the reattach's time on its own, the cast report.)
