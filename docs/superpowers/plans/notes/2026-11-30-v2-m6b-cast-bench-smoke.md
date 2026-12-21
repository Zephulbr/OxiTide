# V2 M6b smoke checklist: casting on the owner's bench (TIDAL Connect)

- **Date:** 2026-11-30
- **Status:** Open (owner). Windows only. Needs the real app, a person, the PC, the bench receiver, the paired phone
  and a TIDAL account. The owner has no Connect hardware: the "device" here is the bench of the spec's §8, TIDAL
  desktop's own receiver `tidal_connect_application.exe` with the connect probe's `bench-host` as its host, made
  findable by `bench-host --advertise`. The automated gates ran on every task (the plan's "As landed" notes) and
  S18 measures a cast against a fake device (`docs/agents/perf.md`). What only a real device shows (its audio, its
  volume, its own controls, its power) is in the tester's note, `2026-11-30-v2-m6b-cast-device-smoke.md`, and
  listed below as "not run on the bench".
- **Plan:** `2026-11-28-v2-m6b-connect.md` (T57, T58, T62–T66; T65b). Spec:
  `2026-11-25-oxitide-tidal-connect-design.md` (TC-D1–TC-D13, §5–§8).

Run the preview build of the integration branch (`npm --prefix ui run app:dev`, or the `app:build` installer). It
is **OxiTide Preview**, with its own data folder (`%APPDATA%\OxiTide Preview`). The cast log is on by default in a
preview (Settings → Connections → TIDAL Connect, *Keep a cast log*); it is
`%APPDATA%\OxiTide Preview\logs\oxitide-preview-cast.jsonl` (Settings → *Open logs folder*). Keep it, with *Copy
cast report*'s text and `bench-host`'s log: they are this smoke's evidence. Tick each item with one line on what
was exercised (`AGENTS.md`, Workflow); a failure gets a line and a follow-up, not a tick.

## 0. The bench

What it is and what it can show (spike note `2026-11-23-tidal-connect-sender-spike.md` §Bench, receiver spike
`2026-10-09-tidal-connect-receiver-spike.md`, the probe's README "Local bench"):

- The receiver holds a TIDAL-issued certificate and speaks the Connect protocol to OxiTide on `:2019`; its host
  socket is `:9000`, fixed, so there is **one receiver per PC**. It does not advertise itself; `bench-host
  --advertise` announces it as **"OxiTide bench"** (TXT `id=oxitide-bench-0001`, `mn=RemoteDesktop`) at this PC's
  own addresses, LAN address first.
- `bench-host` **plays no audio**: it answers like TIDAL desktop's host (status, a progress clock that ticks while
  "playing") and logs what the receiver passed on. It **never reports volume back** (probe 2's P3 "bench gap"),
  never finishes a track (its clock runs past a track's end; ignore that), and has no controls of its own.
- The receiver's **autoplay is unreliable**: a cast may start only on OxiTide's explicit `play`, up to about 3 s
  after the load.
- It **may crash when a session ends** (Stop, quit, sign-out, another controller); restart it before the next item.

`bench-host`'s console (and its log, `connect-probe-<time>.log` in the folder it runs from) is where to see what
arrived: `bench <- play` / `pause` / `stop` / `seek` with the position, `bench: PREPARE track <id>` for each track
the receiver loads (a skip, a Previous to another track, a queue row clicked), `bench <- setVolumeMute` with the
level, `bench: host socket closed` when the receiver goes away.

### Setup

1. **Close TIDAL desktop** completely (tray icon too: it runs its own receiver on the same ports). Check that no
   receiver is left: `Get-Process tidal_connect_application -ErrorAction SilentlyContinue` shows nothing.
2. **Start the receiver** (probe README's recipe):

   ```powershell
   $exe = Get-ChildItem "$env:LOCALAPPDATA\TIDAL" -Recurse -Filter tidal_connect_application.exe | Select-Object -First 1 -ExpandProperty FullName
   Start-Process $exe -WindowStyle Hidden
   ```

3. **Start `bench-host --advertise`** from a checkout of `spike/connect-bench-advertise` (the probe is not on the
   integration branch; a separate worktree is simplest), in its own terminal:

   ```powershell
   cd tools\connect-probe
   cargo run -- bench-host --advertise
   ```

   Its first line reads `bench: advertising "OxiTide bench" … at <LAN address>, …, 127.0.0.1 (TXT: …)`: write the
   addresses down for §8's leak check. Then `bench: connected to the receiver binary's host socket`. If Windows
   Firewall asks about the probe's exe, allow private networks (the phone's apps query it over mDNS). Optional
   check from another terminal: `cargo run -- discover` lists "OxiTide bench" at the LAN address, port 2019.
4. **Sign OxiTide Preview in** to TIDAL, and pair the phone remote. Queue a mix of TIDAL tracks and a few Local
   ones.

**Restarting the receiver between runs:** when it crashes or after a session ends, `bench-host` logs `host
socket closed` and `waiting for the receiver to come back`, and keeps advertising. Run step 2's `Start-Process`
again (check with `Get-Process` first that none is left); `bench-host` reconnects on its own. **To stop the bench:**
Ctrl+C in `bench-host` (it logs `advertisement withdrawn`), then `Stop-Process -Name tidal_connect_application`.

## 1. First run, discovery and the device list (T57, T58, T64)

- [ ] Fresh preview data folder (or *Show Connect devices* never turned on): the player bar's quality menu shows
      the TIDAL Connect section as one line, "TIDAL Connect devices are hidden.", with *Show Connect devices*;
      no Windows Firewall prompt has appeared yet (nothing opened a socket).
- [ ] Turn it on from the menu: the menu stays open, "Looking for devices…", and the line "Allow OxiTide on private
      networks if Windows asks." shows. Windows asks about the firewall now (or not at all): choose *Private
      networks*. Write down whether it asked. "OxiTide bench" appears within about 5 s.
- [ ] Close the menu while it looks, open it again: a new browse starts (no stale list); Settings → Playback →
      Output shows the same section.
- [ ] After the first cast (§2) the bench is a known device: the next time the menu opens it shows at once as
      "Looking…", then turns into a normal row when found. Stop `bench-host` (Ctrl+C: its goodbye) and open the
      menu: after about 5 s the row reads "Not found" with *Search again*. Start `bench-host --advertise` again and
      press *Search again*: the row comes back. The firewall line no longer shows (a device is known).
- [ ] Settings → Connections → TIDAL Connect lists "OxiTide bench" under the known devices; *Forget* removes it (the
      menu goes back to browsing only). Cast once more so it is known again.
- [ ] Disabled reasons: signed out, a row reads "Sign in to TIDAL"; with a queue of Local tracks only, "This queue
      has no TIDAL tracks". Neither row casts.

## 2. Casting (T63, T64, T66)

- [ ] Playing on the PC, cast to the bench **from the quality menu**: the row shows "Connecting…"; `bench-host`
      logs `PREPARE track <id>` for the playing track, a `seek` to about the PC's position and `play` (on its own
      or on OxiTide's explicit `play` within about 3 s); the PC goes quiet. The cast chip in the player bar's controls row,
      right of the transport, shows the cast mark, "OxiTide bench" and *Stop* (hover: "Playing on OxiTide bench"); the quality plate carries the cast mark; the position moves on
      from where the PC was.
- [ ] Paused on the PC, cast **from Settings → Playback → Output**: the bench loads the track at the paused
      position (`PREPARE`, `seek`) and stays paused (no `bench <- play`).
- [ ] A queue with Local tracks: a notice says how many Local tracks won't play on the bench; Local rows in the
      queue read "Not on OxiTide bench …"; a skip from the TIDAL track before them goes straight to the TIDAL track
      after them (`PREPARE` with that track).
- [ ] While casting: "Not applied while casting" beside EQ, crossfade, AutoMix and ReplayGain in Settings (and on
      the rack's amp and EQ); the quality tiers are disabled in the quality menu, which explains that the device
      streams from TIDAL itself.
- [ ] The casting views in each mode, on screen (T64, T66's trim: the device is named once): **Atmosphere** and
      **Instrument**: the cast chip, the player bar's third line unchanged from not casting, Now Playing's badge (the
      cast mark and tier), the mini player's chip; **Rack**: the display line with its *Stop* key and the CAST lamp,
      the info window's Quality row (the tier) and the Output lamp "TIDAL Connect" with the device in its tooltip.
      Note any view that names the device twice or not at all. The bar keeps its height while the chip shows. Narrow
      the window: the chip's text ellipsizes, then it drops to the cast mark and a round *Stop* key, which stays at
      every width; it never overlaps the transport or the controls, and the transport stays centred while both
      sides fit.

## 3. Transport and volume

- [ ] From the desktop: pause, play, next, previous, a seek on the progress bar, a click on another queue row, repeat
      one / all / off: `bench-host` logs each within about a second (`pause` / `play`, `PREPARE` for a new track,
      `seek` with the position), and the PC's position and state follow the bench's reports.
- [ ] Volume from the desktop slider: `bench-host` logs `setVolumeMute` with the new level. The bench never reports
      volume back, so the slider must not jump. The PC's own saved volume is unchanged after the cast (check after
      §7's stop: the PC plays at its old level).
- [ ] **Media keys** (keyboard play/pause, next, previous), the **taskbar** thumbnail buttons, the **global hotkeys**
      (if bound; volume up/down logs `setVolumeMute` and is not saved as the PC's): each reaches the bench's log.
- [ ] **The phone remote**: Now Playing shows "OxiTide bench" on its device line; play/pause, next, previous, seek
      and volume from the phone reach the bench's log.
- [ ] **Previous past and before 3 s** (T66): casting, Previous after 3 s restarts the track (a `seek` to 0 or a
      `PREPARE` of the same id, no other track), within the first 3 s it goes to the previous track (`PREPARE` of
      its id). **On the PC** (not casting), the same from the player bar, from the media key and from the taskbar's
      previous button.
- [ ] Edits while casting: *Play next*, *Add to queue*, remove a row, drag a row to another place, clear the rest of
      the queue: after each, a skip plays the track the edited queue says is next (the player bar's title, and a
      `PREPARE` in the bench's log). A long queue (an album list of a few hundred tracks) casts and edits without
      stalls.

## 4. The phone starts and stops a cast (TC-D12)

- [ ] On the phone remote, *Play on* lists the known devices (found / not found after a short look) and is hidden
      while *Show Connect devices* is off or nothing is known. *Play on* → OxiTide bench casts; the desktop shows
      the strip and `bench-host` logs the load.
- [ ] *Stop* on the phone's device line stops the cast; the PC holds the queue paused at the bench's track and
      position. The phone cannot add a new device (only known ones are listed). Restart the receiver if it crashed.

## 5. Moving playback (T66)

- [ ] **A switch between two devices, playing:** not run: one device (one receiver per PC). Covered by the
      controller's tests and the tester's optional item.
- [ ] **A switch, paused:** not run: one device; as above.
- [ ] While a cast connects, other device rows are held back ("Wait until … has connected"): not run: one device;
      as above.
- [ ] **A PC output picked while casting, playing:** in the quality menu (or Settings → Output) pick a PC output
      (the current one too): the cast stops (`bench-host` logs the session's end) and the PC plays on from the
      bench's point, audibly. **Paused:** the PC stays paused there. The cast log's stop line says `to_pc`.

## 6. The session ends without the desktop (T63, T66)

- [ ] **Another app takes the bench over:** if TIDAL's own app on the phone lists "OxiTide bench" in its device
      picker (the receiver spike drove the receiver from it), pick it there while OxiTide casts. The desktop shows
      "Casting to OxiTide bench … ended on the device. Playback is paused on this computer."; the phone remote shows
      its notice; the PC holds the queue paused at that point. Copy the cast log's `cast_stopped` line
      (`device_ended`): what does `suspended` read? Restart the receiver afterwards. If TIDAL's phone app does not
      list the bench, write "not run: TIDAL's phone app does not list the bench" (the tester's note covers it).
- [ ] **A lost socket, back in time:** casting, stop the receiver (`Stop-Process -Name tidal_connect_application`)
      and start it again within about 5 s. The strip reads "Reconnecting to OxiTide bench…"; `bench-host`
      reconnects to the new receiver; OxiTide's reconnect gets through (cast log: `socket_lost`, then `reconnect`
      with `ok`). A restarted receiver has no session, so expect `joined: false` and a fresh load (`PREPARE`):
      note whether the cast goes on at the same track and about the same position. This is a lost socket, not the
      device ending the session: no "ended on the device" notice.
- [ ] **A lost socket for good:** casting, stop the receiver and leave it stopped. After the reconnects (about
      20 s): "Lost connection to OxiTide bench. Playback is paused on this computer.", and the PC holds the queue at
      the last known point (cast log: `socket_lost`, `reconnect` lines with `ok: false`, a `lost` stop). Restart the
      receiver.
- [ ] Optional, the network itself: the bench's traffic stays inside the PC (OxiTide reaches it at the PC's own LAN
      address), so pulling the network (`scripts/smoke/`'s toggle) may or may not break the socket. Try it once
      for about 10 s while casting and write what happened.

## 7. Quit, leave and the next start (TC-D3, TC-D10, TC-D11)

- [ ] *When I quit while casting* = *Ask*: the tray's Quit shows the window and "Quit while casting?" with *Stop
      playback on OxiTide bench* focused, *Leave it playing* ("It may stop after a while"), *Cancel* and "Don't
      ask again". *Cancel* stays and casting goes on.
- [ ] *Stop playback on OxiTide bench*: `bench-host` logs the session's end within a second and the app quits; the
      cast log has the stop. Restart the receiver if it crashed.
- [ ] Cast again and quit with *Leave it playing*: the app quits; the receiver keeps the session (`bench-host`'s
      clock keeps running, no end in its log). Start the app again within a few minutes: "Still playing on OxiTide
      bench?" with *Reconnect* / *Stop it*. *Reconnect*: the app follows the bench's track and position without
      restarting it (no new `PREPARE`; the rejoin, T63's "needs a real run"). The bench streams nothing, so how
      long a device plays on its own is the tester's item.
- [ ] Again with *Leave it playing*, then *Stop it* at the next start: the session ends in `bench-host`'s log; no
      banner the start after.
- [ ] Again, but stop the receiver yourself (and start it again) before starting the app: no banner (or it says the
      device stopped); the cast log's `reattach` line says what it found.
- [ ] "Don't ask again" with *Stop* (then with *Leave*): the setting changes and the next quit does not ask.
- [ ] A **window close** with close-to-tray **off** goes through the same choice as the tray's Quit; with *Leave*,
      the app exits cleanly and the tray icon goes away (T63's "needs a real run").
- [ ] **Windows sign-out or shutdown while casting** (OS shutdown or log-off): the receiver and `bench-host` end
      with the session too, so the bench's own state says nothing here; the evidence is the cast log's `exit` stop
      after signing back in. This is whether `RunEvent::Exit` runs on Windows' log-off (T63's "needs a real run").
      Start the bench again (Setup 2 and 3).
- [ ] **Sign out of TIDAL while casting**: the cast stops first (the session's end in `bench-host`'s log), then the
      sign-out.

## 8. The cast report

- [ ] Settings → Connections → TIDAL Connect → *Copy cast report*: "Cast report copied"; the text lists the app
      version, identity, Windows version, a count per kind and the events. Search it and the `.jsonl` for the
      account's user id, the access token's first characters, any queue id, the bench's id `oxitide-bench-0001`
      and the addresses `bench-host` advertised (Setup 3): none appears; the device shows by its name only. Paste
      the report below.

## 9. Open points this run answers (from T62's "Unverified on a device")

Write what was seen; none of these blocks the tick of the items above.

- [ ] The end of the queue with repeat off: not run on the bench (`bench-host` never finishes a track). The
      tester's note has it as an optional item.
- [ ] Removing the bench's current track from the queue: what the receiver does (the app selects the engine's
      current one; look for a `PREPARE` in `bench-host`'s log).
- [ ] *Play next* at the front and moving a row to the very top (the queue API's `prepend` and a move with no
      anchor): skips play them in the new order.
- [ ] Mute on the device itself: not run on the bench (no device controls).

## Not run on the bench

What the bench cannot show, and where it is covered:

| Item | Why not on the bench | Where |
|---|---|---|
| The device's audio (the music moves to it, no gap) | `bench-host` plays nothing | Tester's note, steps 2–5 |
| The volume echo (the device's level, a change made at the device) | `bench-host` never reports volume (P3 bench gap) | Tester's note, step 6 |
| A stop pressed at the device, and its `suspended` | `bench-host` has no controls | Tester's note, step 10 |
| Another app taking the device over | Only if TIDAL's phone app lists the bench (§6) | Tester's note, step 11 |
| The device powered off while casting | Killing the receiver is a lost socket (§6), not a device going away | Tester's note, step 12 |
| The device's own autoplay | The receiver's is unreliable; OxiTide sends `play` | Tester's note, step 2 |
| How long a device plays on after *Leave it playing* | The bench streams nothing (no token in use) | Tester's note, step 13 |
| The end of the queue | `bench-host` never finishes a track | Tester's note, optional |
| A switch between two devices (§5) | One receiver per PC: not run: one device | Controller tests; tester's note, optional |

## Results

(Fill in: date, build and commit, the receiver's TIDAL version, the probe commit `bench-host` ran from, which items
passed, the firewall prompts, whether TIDAL's phone app listed the bench and the `suspended` value if so, the lost
socket's `joined` value, the cast report.)

### Run 1 (2026-12-01, partial: stopped at a bug)

- **Build:** `npm --prefix ui run app:dev` at `v2/t9-integration` `0dbfa24f` (OxiTide Preview 2.0.0-0, debug). Receiver:
  TIDAL desktop 2.48.0's `tidal_connect_application.exe`. `bench-host --advertise` from `spike/connect-bench-advertise`
  `41b906c6` (advertised at 192.168.1.189, 172.17.16.1, 127.0.0.1).
- **§2, first cast (quality menu, playing):** the bench got `PREPARE` of the playing track, `seek` to the PC's
  position (3:15) and `play` at once; the strip read "Playing on OxiTide bench" with *Stop* and the plate carried
  the cast mark (owner's screenshot). Pass, bench side and strip.
- **§3, transport (desktop, tray, phone remote):** pause/play, next (five quick ones too, ~0.5 s apart, each a
  clean `PREPARE`), seeks, volume (`setVolumeMute` with the slider's level) all reached the bench within
  milliseconds. Repeat was accepted (no `command_failed`; the receiver keeps repeat itself, so `bench-host` never
  sees it). Shuffle, playing and paused, changed nothing on the bench, as it should. Volume levels were often sent
  2–3 times ~100 ms apart (harmless; T67a dedupes them).
- **§4, the phone:** *Stop* on the phone ended the session (`stop`, `releaseResources`, session state 0; cast log
  `cast_stopped` reason `phone`); the receiver did not crash. *Play on* → OxiTide bench cast again (`cast_started`
  by `phone`) at the stopped track and position (0:01), and stayed paused. Pass.
- **Bug (T67a):** starting a **new album while casting** ended the cast with "OxiTide bench didn't respond":
  `selectQueueItem` rejected with 1003, then `loadCloudQueue` with no result after 10 s, `cast_stopped` reason
  `load_failed`, though the bench had loaded the new album's first track. An earlier queue replacement (22:18:50Z)
  took the edit path: five selects rejected with 1003, the bench changed track three times in 200 ms, and a
  `refreshQueue` got no result; the cast survived it. §3's edit items wait for T67a.
- **Re-run after T67a–T67c (01:30, local):** four list switches while casting (154- and 291-track playlists, Play
  and shuffle) each became one new queue and one `PREPARE`; no `1003`, `1002` or "didn't respond". After the
  rebuild the app rejoined the still-running session (`reattach` found paused, `joined=true`).
- **Noted, not changed yet (owner, 2026-12-01):** while a cast starts, the bar shows the PC's "Waiting for
  network…": the controller reports buffering until PLAYING, and the bench sits PAUSED until the 3 s fallback
  `play`. Casting should say "Starting on <device>…" instead (a new string).
- **UI change asked for (T67b):** the cast chip moves from its own row above the controls to beside the transport.
- **§8, cast report:** *Copy cast report* worked. The report and the `.jsonl` name the device only ("OxiTide bench"):
  no user id, token, queue or item id, the bench's `oxitide-bench-0001` or an advertised address. Pass. The report:

  ```
  Cast report: the last 7 days
  App: OxiTide Preview 2.0.0-0 (preview identity, debug build)
  OS: Microsoft Windows [Version 10.0.26300.9974] (windows x86_64)
  Cast log: on

  Events: 13
    cast_started: 2
    cast_stopped: 2
    command_failed: 8
    server_error: 0
    socket_lost: 0
    reconnect: 0
    token_renewed: 1
    reattach: 0

  2026-11-30T22:01:11Z  cast_started  by desktop on "OxiTide bench"
  2026-11-30T22:07:41Z  token_renewed  next state playing
  2026-11-30T22:18:50Z  command_failed  selectQueueItem resultCode 1003
  2026-11-30T22:18:50Z  command_failed  selectQueueItem resultCode 1003
  2026-11-30T22:18:50Z  command_failed  selectQueueItem resultCode 1003
  2026-11-30T22:18:51Z  command_failed  selectQueueItem resultCode 1003
  2026-11-30T22:18:51Z  command_failed  selectQueueItem resultCode 1003
  2026-11-30T22:19:00Z  command_failed  refreshQueue resultCode -1
  2026-11-30T22:20:35Z  cast_stopped  reason phone
  2026-11-30T22:20:39Z  cast_started  by phone on "OxiTide bench"
  2026-11-30T22:27:03Z  command_failed  selectQueueItem resultCode 1003
  2026-11-30T22:27:13Z  command_failed  loadCloudQueue resultCode -1
  2026-11-30T22:27:13Z  cast_stopped  reason load_failed
  ```

### Run 2 (2026-12-01, 02:00–04:00 local, after T67a–T67d)

Build: `app:dev` at `v2/t9-integration` (T67c `c0892293`, then T67d `d3ed4577` from 03:22). Same receiver and probe as
Run 1. Evidence: the cast log, the app log and `bench-host`'s logs (session scratchpad).

- **§2:** paused cast from Settings → Output loaded paused and stayed paused (55 s until play). Local tracks: the
  notice, "Not on OxiTide bench" rows and Next skipping them, as listed (owner). The chip beside the transport
  (T67b). Pass.
- **§3:** Previous after 3 s restarts the track (one `PREPARE` of the same id), within 3 s goes back; queue edits
  (play next, add, remove, drag, clear) with no `command_failed`; new lists (album, 154- and 291-track playlists,
  Play and shuffle) each one new queue and one `PREPARE` (T67a, T67c). Pass.
- **§5:** a PC output picked while casting: paused (03:24:54, 03:26:28) and playing (03:31:46, the DX5) end with
  `to_pc`, the PC plays on from the bench's point when it was playing. Three earlier stops while playing logged
  `user`, not `to_pc` (03:26:01, 03:26:06, 03:31:22); most likely the menu's adjacent *Stop casting* row; watch.
- **§6:** lost and back: `socket_lost`, `reconnect` 1 `ok: true`, `joined: false` (3 s), a fresh load at the same
  track; no "ended on the device" (owner saw "Reconnecting…" then casting). Lost for good: three failed reconnects,
  `cast_stopped` `lost` at 25 s. Pass. (The bench's own stand-in host was restarted 1 s after the reload, so the
  bench lost that load: a bench artefact.) Another app taking the bench over, the network toggle: not run.
- **§7:** Ask → *Leave it playing* (`left_playing`) → next start's banner → *Reconnect*: `reattach` (found paused,
  2:51), no new `PREPARE`, the bar followed (T67d). *Leave* → *Stop it*: `reattach`, then `endSession` at once.
  "Don't ask again" with Stop: the next quit stopped without asking (`quit`). Sign-out while casting: `signed_out`,
  the session ended first. Pass. Windows sign-out: not run.
- **§1:** signed out, "Sign in to TIDAL"; Local-only queue, "This queue has no TIDAL tracks"; `bench-host` stopped
  (killed, no goodbye): browses found 0 and the row read "Not found"; restarted, *Search again* found it; *Forget*,
  then a cast made it known again. Pass. First-run firewall prompt: not run (fresh data folder).
- **Receiver crashes:** after the stops at 03:31:47 and 03:39:49 (restarted each time); after the second the app
  logged `cast_lost` for a cast it had already stopped (noise, the cast log is right).
- **Follow-ups (owner, 2026-12-01; not changed yet):**
  1. While a cast starts, "Starting on <device>…" instead of the PC's "Waiting for network…".
  2. The time sticks at a seek target while casting: `reconcileSeek` releases the pin only on a position within
     500 ms of it, and a cast device's first report after a seek is already further on (seen at 13:01 for minutes).
  3. Signed out, the Connect row's "Sign in to TIDAL" becomes a button that opens the TIDAL sign-in section.
- **Still open from T67:** what held the playback worker at the 01:30 reattach (T67d); a `1003` on a long list's
  rest after a re-create (not seen in Run 2).
