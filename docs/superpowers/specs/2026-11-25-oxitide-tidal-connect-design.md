# OxiTide — TIDAL Connect casting (design)

- **Date:** 2026-11-25
- **Owner:** V
- **Status:** Agreed with the owner except §11's open points. TC-D1–TC-D4 were agreed on 2026-11-25;
  TC-D5–TC-D13 on 2026-11-28, with TC-D12 changed (the phone may start a cast to a device the PC has
  cast to before). Probe 2 (§9, published as `connect-probe-2` on 2026-11-28) gates the M6b plan:
  TC-D1, TC-D2 and TC-D3 rest on device calls no one has run yet, and each has a fallback in §9.
- **Parents:** V2 spec `2026-10-17-oxitide-v2-modular-sources-design.md` (§2 item 10, V2-D43,
  milestone M6b, §9 item 11).
- **Research:** `plans/notes/2026-11-23-tidal-connect-sender-spike.md` (protocol, cloud queue API,
  the bench and the WiiM run). The receiver direction is `plans/notes/2026-10-09-tidal-connect-receiver-spike.md`.
- **Trigger:** GitHub issue #11 (WiiM Pro).

**Evidence tags used below:**
- **[WiiM]** seen on the WiiM Pro, firmware 4.8.833748, on 2026-11-24.
- **[bench]** seen against TIDAL's receiver binary `tidal_connect_application.exe` (TIDAL desktop 2.48.0).
- **[code]** read from TIDAL desktop's main process or its web bundle; not run.
- **[untested]** nobody has seen it.

## 1. Goal

From OxiTide, pick a TIDAL Connect device on the LAN (WiiM, Bluesound, …) and play the TIDAL part of
OxiTide's queue on it. The device streams from TIDAL itself, and OxiTide stays the remote control.
Everything that follows playback keeps working while casting: the player bar, queue, tray,
taskbar buttons, SMTC/MPRIS, Discord, history, scrobbling, autoplay, the sleep timer and the phone
remote. Stopping the cast brings playback back to the PC at the same track and position.

## 2. Scope

**In (M6b):**
- mDNS discovery of `_tidalconnect._tcp` devices.
- A "Connect devices" section in the output menus.
- Start and stop a cast, with a handover each way.
- A cloud queue mirrored from OxiTide's queue (TC-D1).
- Transport, seek, device volume, shuffle and repeat.
- Device status in every playback surface.
- Token upkeep (TC-D2).
- The quit dialog and reattach (TC-D3).
- Local tracks skipped on the device (TC-D4).
- Windows first. Linux builds and runs it (mDNS through `mdns-sd`) under the same "work in progress" label as the rest of Linux.

**Out:**
- OxiTide as a Connect *receiver*; the 2026-10-09 spike found that needs TIDAL's own receiver binary.
- UPnP / DLNA, Chromecast and AirPlay. The V2 spec keeps them out of 2.0.
- Casting videos.
- Group or multi-room casting.
- Casting Local tracks: the device only plays TIDAL ids.
- Starting a cast from the phone remote to a device the PC has never cast to, and finding new devices from the phone (TC-D12).
- Device settings such as inputs, EQ and firmware.

## 3. Decisions

### Agreed with the owner (2026-11-25)

- **TC-D1 — Mirror queue edits.**
  - OxiTide's engine queue stays the master. While casting, every edit is written to the cloud queue and the device follows.
  - Edits covered: play, enqueue, play next, insert, remove, reorder, clear, shuffle on and off, and autoplay's appends.
  - The device reports which item it moved to, and the engine's current index follows (§5.3).
- **TC-D2 — Hand the device an access token only.** This is what TIDAL desktop does [code].
  - OxiTide refreshes before expiry and sends `updateServerInfo` with the new token (§5.5). Casting therefore needs OxiTide running.
  - No refresh token ever leaves the PC.
- **TC-D3 — Quitting while casting asks: stop the device, or leave it playing.**
  - The dialog has *Stop playback on <device>* (default), *Leave it playing* and *Cancel*, plus a "Don't ask again" box (TC-D9) that sets the Settings choice.
  - Exits that cannot ask use the safe default (TC-D10).
  - *Leave it playing* sends no `endSession` and does not delete the cloud queue. The device keeps the session [bench: a dropped controller did not end it].
  - Until the preview's cast log answers it (§9, changed 2026-11-28), the option says the device "may stop after a while".
  - How long the device then keeps playing is unknown. It swapped OxiTide's token for one of its own (`switch_client`), whose lifetime and refresh nobody has seen, so it may be hours or until the queue ends [untested; probe 2 P5].
  - The next start offers to reconnect (TC-D11).
- **TC-D4 — Skip Local tracks on the device.**
  - Only TIDAL items go to the cloud queue. Local items stay in OxiTide's queue, marked "Not on <device>", and the device plays past them.
  - One notice per cast says how many were left out.
  - Stopping the cast resumes on the PC at the device's track. Skipped Local items before it are not replayed.
  - A queue with no TIDAL items cannot be cast. The picker entry explains why.

### Agreed with the owner (2026-11-28)

TC-D5–TC-D11 and TC-D13 as first proposed; TC-D12 changed by the owner to let the phone start a cast
to a known device.

- **TC-D5 — Casting is an engine mode, not a second player.**
  - The engine gains a *remote renderer* mode. It keeps the queue, the current index, shuffle and repeat, and it keeps emitting `State`, `NowPlaying` and `Position`. Transport goes to a `Renderer` trait instead of the decode/output worker, and the renderer's reports become those events.
  - Every subscriber in `build_player` (session saver, tray, thumbbar, SMTC/MPRIS, Discord, scrobbler, history, autoplay, phone remote, device caps) works unchanged. §5.4 lists what each one sees.
  - The alternative, a separate Connect player that every consumer learns about, touches eleven subscribers and doubles the state paths.
- **TC-D6 — Crate layout.**
  - The cloud queue's HTTP calls go in `oxitide-tidal/src/connect_queue.rs` through `TidalClient`, because the repo rule is that all TIDAL HTTP goes through it. They use a new `connectqueue.tidal.com/v1` base, with a sibling test path as the OpenAPI base has.
  - The device side goes in a new crate, `crates/oxitide-connect`: discovery, the TIDAL CA bundle and verifier, the WebSocket session, the message types and the sync state machine. It depends on `oxitide-core` and `oxitide-tidal`, and implements the `Renderer` trait, which lives in `oxitide-audio`.
  - The app wires it: commands, config, UI events.
  - It is built from the probe's modules, rewritten to the workspace's rules. The probe stays a tool.
- **TC-D7 — Trust only TIDAL's Connect CA.**
  - The rustls verifier holds the "TIDAL Root CA" → "TIDAL TS CA" chain from `websocket.js` as its only anchor, requires server-auth usage and does no name check, as the probe did. It never uses the plain `ws://` path, and it never falls back to the OS store or Mozilla roots.
  - Tests inject a test CA through a constructor that config cannot reach.
  - A chain that fails ends the attempt with a "This device's certificate isn't from TIDAL" notice, and nothing is sent.
- **TC-D8 — Discovery only on demand.**
  - mDNS browses while a picker with the Connect section is open, and for up to 5 s when a cast starts or reconnects. No socket is open otherwise, so idle cost is zero.
  - Devices are keyed by TXT `id`, shown by `fn`, and merged across addresses; the probe's rules apply, preferring a private LAN IPv4.
  - The last device is remembered by `id` and name so the picker can show it at once as "looking…".
  - Every device a cast **started from the desktop** reached is also kept as a *known device* (`id` and name, at most 8, the oldest used dropped first) in `config\cast_devices.json`. Settings → Connections → TIDAL Connect lists them with *Forget*. This is the list the phone may cast to (TC-D12).
- **TC-D9 — Settings → Connections → TIDAL Connect** (Settings → Playback until 2026-12-21, SP-D1).
  - "When I quit while casting": *Ask* (default), *Stop the device*, *Leave it playing*.
  - "Show Connect devices", **off by default** (owner, 2026-11-28: no firewall prompt for anyone without a Connect device); off hides the section, shows a one-line way to turn it on in the output menus instead, and never opens the mDNS socket.
- **TC-D10 — Exits that cannot ask stop the cast.** These are the updater's install path, an OS shutdown or log-off, and a second instance's exit request.
  - `run_exit_work` sends `endSession {stopCasting: true}` with a 300 ms send budget, inside its one-second limit.
  - The queue `DELETE` is best effort in the same budget. A queue it misses is listed in `cast.json` and deleted at the next start.
- **TC-D11 — Reattach.**
  - `config\cast.json` holds the device `id`, its name, the session id, the cloud queue id and etag, and the OxiTide queue revision it mirrors. It is written when a cast starts and removed when it ends cleanly.
  - At the next start, after `startup_background_done`, a file left by *Leave it playing* or a crash leads to one 5 s browse for that `id`. If the device is found, a banner reads "Still playing on <device>?" with *Reconnect* or *Stop it*.
  - *Reconnect* sends `startSession`, which came back `joined: true` on the bench and is [untested] on the WiiM. It reads the device's status, then restores the mirror: re-read the cloud queue and map it back onto the restored OxiTide queue (§5.3).
  - A device that is gone, or a session that does not rejoin, leads to the queue `DELETE` and the file's removal.
- **TC-D12 — Phone remote** (changed by the owner, 2026-11-28; first proposed as no cast control from the phone).
  - The phone sees cast state, and its transport, queue and volume work while casting, through the same commands as on the desktop.
  - **The phone may start a cast, but only to a known device** (TC-D8): one a cast started from the desktop has reached before. The desktop's own first cast to a device is what approves it, so a paired phone can never send the login to a device the owner has not chosen at the PC.
    - The phone's player shows *Play on* with the known devices. Opening it makes the PC browse for those ids for up to 5 s (the TC-D8 rule) and marks each found or not found. The phone never starts a general browse and never sees devices that are not known.
    - Choosing one sends `remote_cast_to { deviceId }`. The PC refuses an id that is not in the known list (`forbidden`), then runs the desktop's own path: browse for that id, TC-D7's CA check, session, queue, handover (TC-D13). A device whose TXT `id` is now answered from another address is the same device; one whose certificate fails is refused as on the desktop.
    - With "Show Connect devices" off, the phone's *Play on* is hidden and the command is refused: no mDNS socket opens because of the phone.
  - **The phone may stop a cast** (`remote_stop_cast`): the handback of TC-D13, leaving the PC paused at the device's track and position. *Leave it playing* stays a desktop choice (the quit dialog).
  - Finding new devices, forgetting known ones and the Connect settings stay on the desktop.
  - `RemoteState` gains `castDevice: string | null`; the phone's device list is `RemoteCastDevice { id, name, found }` (camelCase, mirrored in `api.ts`).
- **TC-D13 — Handover.**
  - **Start:** the engine stops its local session at once and releases the output as a pause does. It records the current index and position, and the renderer loads from that item at that position with `autoplay` equal to whether it was playing. The bench showed `autoplay` is unreliable, so an explicit `play` follows after 3 s without PLAYING; the WiiM started by itself [WiiM].
  - **Stop:** take the device's current item and progress, `endSession`, delete the cloud queue, and leave the engine paused on that item at that position. Nothing starts sounding from the PC's speakers by surprise, and *Play* resumes there.
  - **Device lost** (socket closed without `notifySessionEnded`, or no pong for 15 s): three reconnects with backoff (2, 5, 10 s) through `startSession`. Then stop as above with the last known item and progress, and the notice "Lost connection to <device>".

## 4. Protocol use (summary; details in the spike note §2–§4)

| Step | Call | Evidence |
|---|---|---|
| Find | mDNS `_tidalconnect._tcp.local.`; TXT `fn`, `id`, `mn`, `ve` | [WiiM] |
| Connect | `wss://<ip>:<port>`, TIDAL CA only, no client certificate | [WiiM] 1 certificate presented |
| Session | `startSession {appId, appName, sessionCredential: <user id>}` → `notifySessionStarted` | [WiiM] `joined: false`; [bench] `joined: true` after a dropped controller |
| Queue | `POST queues` (≤ 100 items per request; more by `PUT … items` append) | [WiiM] 3 items |
| Load | `loadCloudQueue` with `contentServerInfo` + `queueServerInfo` (`switch_client`, `r_usr`, access token only) | [WiiM] played on its own |
| Transport | `play`, `pause`, `next` | [WiiM] |
| Transport | `previous`, `seek`, `setVolume`, `setMute`, `selectQueueItem`, `setRepeatMode`, `setShuffle` | [code] + probe 2 |
| Queue edits | `PUT/PATCH/DELETE queues/{id}/items` with an `If-Match` chain, then `refreshQueue {queueId}` | [code] + probe 2 |
| Tokens | `updateServerInfo` with new server infos | [code] + probe 2 |
| End | `endSession {sessionId, stopCasting: true}` → the device closes the socket | [WiiM] |
| Clean up | `DELETE queues/{id}` with `If-Match` | [WiiM] |

Device → OxiTide: `notifyPlayerStatusChanged` (state, progress about every 0.5 s while playing
[WiiM]), `notifyMediaChanged`, `notifyQueueChanged`, `notifyQueueItemsChanged`,
`notifyDeviceStatusChanged` (volume, mute) [WiiM], `notifyRequestResult`, `notify*ServerError`,
`notifySessionEnded`. Each command carries a `requestId`. A `resultCode` other than 0 is an error
for that command (§5.7).

## 5. Design

### 5.1 Components

| Piece | Where |
|---|---|
| `Renderer` trait, renderer mode, mapping renderer reports to `PlaybackState` | `oxitide-audio/src/engine.rs`, new `render.rs` |
| Cloud queue client (create, page in, append, move, remove, delete, ETags) | `oxitide-tidal/src/connect_queue.rs` |
| Proactive refresh and a token-change signal (§5.5) | `oxitide-tidal/src/client.rs` |
| Discovery, TIDAL CA verifier, WebSocket session, messages, sync | `crates/oxitide-connect/` (new) |
| Commands, `cast.json`, settings, quit dialog, startup reattach, exit path | `oxitide-app`: `commands.rs`, `cast.rs` (new), `config.rs`, `main.rs` |
| Connect section in the output menus, casting banner, Settings → TIDAL Connect | `ui/` |

### 5.2 Renderer trait (sketch)

```rust
pub trait Renderer: Send + Sync {
    /// Load `items` (TIDAL items only, in play order) and start at `start`.
    fn load(&self, items: &[QueueItem], start: usize, position_ms: u64, play: bool);
    fn play(&self); fn pause(&self); fn seek(&self, ms: u64);
    fn select(&self, index: usize);            // next / prev / a click in the queue
    fn set_volume(&self, level: f32);
    fn set_repeat(&self, mode: RepeatMode);
    fn queue_changed(&self, items: &[QueueItem], rev: u64, current: Option<usize>);
    fn stop(&self, keep_playing: bool) -> Option<(usize, u64)>; // last item + progress
}
pub enum RenderReport {
    Status { playing: bool, buffering: bool, progress_ms: u64, duration_ms: u64 },
    Current(usize), Volume(f32), Ended, Error { code: String, message: String }, Lost,
}
```

- The engine calls the renderer from its command thread and never blocks on the network. The renderer owns a Tokio runtime or task set, so the engine keeps its sync style. Reports come back on a channel the engine worker selects on.
- **The device advances; the engine follows.** At a natural track end the device moves through the cloud queue on its own, and `setRepeatMode` (off, all, one) is kept equal to the engine's repeat so it does the same as the engine would. Every device move, whether a track end or its own app or button, arrives as `notifyMediaChanged`, and the engine moves its index to match (§5.3).
- **User actions select.** `Next`, `Prev` and a click in the queue become `select(index)`, using the engine's own next and previous rules: repeat, the "restart if past 3 s" rule, and skipping Local items while casting. The device's `next` / `previous` are not used, so one rule decides what a user's skip does.
- A `select` of the current item must restart it. That is probe 2's P2.

### 5.3 Queue mirror (TC-D1, TC-D4)

- **One writer.** A single task in `oxitide-connect` owns the cloud queue, its ETag and the map between engine indexes and cloud item ids. It applies engine queue revisions in order and coalesces bursts: the newest revision wins after 150 ms of quiet.
- **Play order is pushed linear** with `shuffled: false`. OxiTide's shuffle already reorders the vector (`Queue::set_shuffle`), so shuffling on or off is a reorder like any other, and `setShuffle` is never sent.
- **Diffs.** Each revision is diffed against the cloud copy, comparing TIDAL items by `(ref, occurrence)`.
  - Appends and inserts become `PUT items` with `mode` and `item_id`.
  - Moves become `PATCH items {after, ids}`. Removals become `DELETE items/{uid}`.
  - A diff larger than 50 operations, or any `412` (stale ETag), re-creates the queue instead: `POST` the whole TIDAL part, then `loadCloudQueue` at the current item and position. This is likely audible: on the WiiM a load went PAUSED → BUFFERING → PLAYING over about 1.2 s [WiiM]. That is acceptable for a rare path but not per edit, which is why probe 2's P1 matters.
  - After a set of writes, `refreshQueue {queueId}` tells the device to re-read. A probe 2 item checks that the device keeps playing the current item through it.
- **Large queues:** at most 100 items per request, appended in pages in the background starting from the current item, and capped at 1,000 items. TIDAL's `maxAfterSize` / `maxBeforeSize` of 10 means the device only looks a few items ahead. Past the cap, the window slides as playback moves, with the cap applied around the current item.
- **Local items** have no cloud id. The map skips them, and the device plays past them (TC-D4). If the current OxiTide item is Local when a cast starts, the cast starts at the next TIDAL item.
- **Device moves:** `notifyMediaChanged {itemId}` becomes an engine index through the map, so the engine emits `NowPlaying` as for a local advance. An unknown `itemId` (the device ran off the mirrored window) triggers a re-sync of the window.

### 5.4 What each surface sees while casting

| Consumer | While casting |
|---|---|
| Player bar / UI (`position_feed`) | Same `state` / `position` events. `PlaybackState.cast` (new: `Option<CastInfo { device_name, device_id }>`) shows "Playing on <device>". The song, artist and artwork show as usual (from the device's `notifyMediaChanged` item id, matched to the queue). `stream` is `None`, `dsp_active` false, `bit_perfect` false, with no BP badge. The quality line reads "<device> · <tier>" (§11 point 3): the tier is the track's TIDAL tier capped by the quality sent in `loadCloudQueue`, because the device fetches its own stream and does not report what it plays; it never shows a sample rate or bit depth. Volume is the device's (below), so `volume_fixed` stays false. |
| Queue view | Unchanged, plus a "Not on <device>" label on Local items (TC-D4). |
| Tray, thumbbar, SMTC/MPRIS, Discord | Unchanged: driven by `State` and `NowPlaying`. Discord says what it says today. |
| History, scrobbling | Unchanged: a play counts from `NowPlaying` and the position ticks, which now come from the device's progress. |
| Session saver | Saves the queue and position as usual, so a crash mid-cast restores locally. The cast itself lives in `cast.json` (TC-D11). |
| Autoplay | Unchanged; its appends are mirrored (TC-D1). |
| Sleep timer | `FadeAndPause` becomes a stepped `setVolume` fade on the device and then `pause`, restoring the device volume for the next play. If a probe 2 check shows `setVolume` is too coarse or slow, it is a plain `pause` at the time. |
| CatJam | No beats while casting: no `Beat` events, and the cat idles. |
| DSP / EQ / crossfade / AutoMix / ReplayGain | Not applied. Their settings stay as they are; Settings shows "Not applied while casting" next to them. |
| Output picker caps learner | Unchanged: it ignores states without bit-perfect exclusive output. |
| Phone remote | `RemoteState.castDevice`; everything else unchanged (TC-D12). |

Volume: the slider sets device volume through `setVolume`, a 0–1 level that matches the device's
`volume.level` [WiiM reports 0.2 / 0.31]. Changes go out at most every 100 ms. The device's reports
move the slider. The PC's local volume is kept and restored on handback.

### 5.5 Tokens (TC-D2)

- **The problem:** `TidalClient` only refreshes after a 401 (`try_refresh`) and says nothing when tokens change.
- **New `TidalClient::ensure_fresh(margin)`** refreshes when `expires_at` is within `margin`, using the same single-flight lock and the same store save.
- **New `TidalClient::token_changes()`** returns a `tokio::sync::watch` generation counter that every successful refresh bumps.
- **While casting**, a task wakes at `expires_at − 5 min` and calls `ensure_fresh`. On every generation bump, whatever caused it, the task sends `updateServerInfo` with both server infos rebuilt from the new access token.
- **`expires_at` of `None`:** `auth.rs` stores `None` when TIDAL's answer omits `expires_in`. Refresh at once when the cast starts. If the answer still has no expiry, refresh every 30 min while casting.
- **A failed refresh** (`Unauthorized`) ends the cast as "Signed out of TIDAL" and the usual session-expired path runs.
- **What is known:** the device swaps OxiTide's token for its own (`switch_client`) and streams on that, so OxiTide's expiry may not matter to playback at all. Probe 2 P5 measures how long a device plays with no updates. P4 shows the device accepts an `updateServerInfo`. Together they decide whether this upkeep is required or just hygiene.
- **Lifetime:** the observed lifetime is at least about 4 h; one run started with 232 minutes left [WiiM log]. The exact `expires_in` is read when probe 2 refreshes.

### 5.6 Commands and events

| Command | Kind | Remote |
|---|---|---|
| `get_cast_devices` → `CastDeviceList` (starts the TC-D8 browse; `cast_devices_changed` events while it runs) | async | `NOT_EXPOSED` |
| `stop_cast_discovery` (the picker closed) | sync | `NOT_EXPOSED` |
| `cast_to { deviceId }` (connect, verify, start the session, create the queue, load) | async; the engine serializes the handover on its command thread | `NOT_EXPOSED` |
| `stop_cast { keepPlaying }` | async | `NOT_EXPOSED` |
| `cast_reattach { reconnect }` (the startup banner's answer) | async | `NOT_EXPOSED` |
| `set_connect_settings` | sync (config writer) | `NOT_EXPOSED` |
| `forget_cast_device { deviceId }` (Settings' known-device list) | sync (config writer) | `NOT_EXPOSED` |
| `remote_cast_devices` → `RemoteCastDevice[]` (the known devices, after a ≤ 5 s browse for their ids) | async | `ALLOWLIST` (phone only) |
| `remote_cast_to { deviceId }` (a known device only; else `forbidden`) | async; the same handover as `cast_to` | `ALLOWLIST` (phone only) |
| `remote_stop_cast` (stops and hands back, as `stop_cast { keepPlaying: false }`) | async | `ALLOWLIST` (phone only) |

- Events: `cast_devices_changed`, `cast_changed` (`CastInfo` or null, a phase such as `connecting`, `casting` or `reconnecting`, and the last notice), and the reattach banner's `cast_reattach_offer`.
- Transport and queue commands do not change. The engine routes them.
- Each command is listed in `generate_handler!` and classified in `remote/rpc.rs`. DTOs are mirrored in `api.ts`.
- **Teardown:** the controller owns a Tokio runtime and is shut down with `shutdown_background`, outside any lock, so it can drop inside an async command. This follows the `TidalResolver` rule.

### 5.7 Errors and notices

All user text goes through `t()` in `app.json`, with translator notes. The phone's `castDevice`
label uses `remote.json`. Logs never contain tokens, the user id, session or queue ids, or the
device's address. They may name the device (its `fn`), and its TXT `id` appears only hashed.

| Case | Behaviour |
|---|---|
| Certificate not from TIDAL | Nothing sent. "This device's certificate isn't from TIDAL." |
| `resultCode` ≠ 0 on a command | The engine state does not move. A failed `load` stops the cast and returns to the PC. A failed transport command shows "<device> didn't respond" once per minute at most. |
| `notifyContentServerError` / `notifyQueueServerError` | One retry: re-send `updateServerInfo`, then re-load at the current item and position. On a second error, stop the cast with "<device> couldn't reach TIDAL". |
| A track the device can't play | It skips, as the engine does for an unavailable track. |
| Socket lost | TC-D13. |
| `cloud-queue-v2` | If `connectqueue.tidal.com/v1` starts answering 404 or 410, casting is unavailable with a "TIDAL changed Connect" message, and the work moves to a follow-up spike. |

### 5.8 UI

- **Output menus:** the player bar quality menu and Settings → Playback → Output gain a "TIDAL Connect" section under the PC's devices.
  - A row shows the device name, a "looking…" state while browsing, and the reason a row is disabled ("This queue has no TIDAL tracks", "Sign in to TIDAL").
  - Selecting a row casts. A cast row shows a stop button.
- **Casting banner:** a strip above the player bar's controls reads "Playing on <device>", with *Stop*. The rack mode's faceplate shows the same through tokens. Per-mode notes go in `ui/design/*/DESIGN.md`.
- **Settings → Connections → TIDAL Connect:** the TC-D9 settings and a short explainer of what is not applied while casting.
- **Quit dialog** (TC-D3): through `lib/dialogs.svelte.ts`, with focus trapped, from both the window's close-to-quit and the tray's Quit.
- **Icons:** Lucide `cast` for the section, `speaker` for device rows.
- **First run:** the first browse may raise a Windows Firewall prompt for mDNS (UDP 5353). The section says "Allow OxiTide on private networks if Windows asks" until a device is first found.

## 6. Security

- **Tokens:** only access tokens leave the PC (TC-D2), only over a TLS socket whose chain verifies against TIDAL's Connect CA (TC-D7). The CA bundle is in the binary; `disableTls` has no equivalent.
- **Credential:** `sessionCredential` is the user id, as TIDAL desktop sends it [code]. It is never logged.
- **Device messages:** parsed into typed structs. Unknown fields are ignored and unknown commands dropped. Text from the device (names, titles) is shown as text only, never as HTML. Each message is capped at 256 KiB.
- **Discovery:** only private, link-local and CGNAT IPv4 addresses are accepted as cast targets, the same ranges the phone remote's accept rule uses. That rule also accepts loopback, ranked last, which keeps the owner's bench on `127.0.0.1` working; a local process still has to present a TIDAL-CA certificate (T56).
- **Phone remote:** a phone can start a cast only to a known device, one the owner first cast to from the desktop, and cannot discover devices (TC-D12). The PC checks the id against the known list itself; the phone's word is never enough. The certificate check (TC-D7) runs on every cast, whoever started it.
- **New dependencies:** `mdns-sd` and `tokio-tungstenite`, with no default features and on the workspace's rustls. Each is checked with `cargo audit` and the `cargo tree -d` duplicate check, and listed in `THIRD_PARTY_NOTICES.md`.

## 7. Performance (PM-D1)

| Situation | Cost |
|---|---|
| Not casting, picker closed | Zero: no socket, no task. Startup reads `cast.json` only when it exists; with no file, nothing runs. |
| Picker open | One mDNS socket and browse until it closes. |
| Casting | One WebSocket with a 15 s ping, about two status messages per second, and a refresh timer. The engine worker is parked: no decode, output or cache. This is expected to cost less CPU and memory than local playback. |
| Sessions with no cast | No change to S1–S17 budgets. |

The M6b plan adds one scripted scenario against a fake receiver: a 1,000-item queue cast plus 50
edits, which must stay within the UI `long_task_max_ms` budget, and no new budget for idle. It is
S18 (T65a), run from a `perf-cast` build whose fake receiver and fake cloud queue live inside the
app (`docs/agents/perf.md`).

## 8. Testing

- **Unit, `oxitide-connect`:**
  - a fake receiver: tokio-rustls with a test CA injected through the TC-D7 test constructor, speaking the §4 messages from recorded fixtures (scrubbed bench and WiiM shapes, no real ids);
  - handshake, session, load, transport, reports, `resultCode` errors and socket loss with reconnect;
  - CA rejection, so nothing is sent on a bad chain;
  - message caps.
- **Unit, `oxitide-tidal`:**
  - `connect_queue.rs` against wiremock: create, paging, append, move, remove, the `412` re-create path, and delete with `If-Match`;
  - `ensure_fresh` and `token_changes`, including `expires_at: None`.
  - Nothing reaches live TIDAL.
- **Unit, `oxitide-audio`:**
  - renderer mode with a fake `Renderer`: handover both ways, index following, repeat and next/prev rules, shuffle as a reorder, the sleep-timer fade, Local items skipped;
  - the state fields subscribers rely on (`queue_rev`, `ended`, `NowPlaying` on each device move).
- **Sync property test:** random edit sequences applied to the mirror must leave the cloud copy equal to the TIDAL items of the engine queue, in order.
- **App:** the commands are in `generate_handler!` and in `ALLOWLIST` or `NOT_EXPOSED`. `remote_cast_to` refuses an id outside the known list and does nothing with "Show Connect devices" off; only a cast started from the desktop adds a known device; the list keeps 8. Reading and writing `cast.json` is tested, and the exit path's 300 ms budget is tested against a stalled fake.
- **UI:** the Connect section, the banner and the quit dialog in jsdom, plus i18n checks.
- **Owner bench (manual):** TIDAL desktop's `tidal_connect_application.exe` on `127.0.0.1` with the probe's `bench-host`, as in the spike. The owner has no Connect hardware; this is the owner's smoke.
- **Device smoke (manual):** a V2 preview build run by issue #11's author on the WiiM, from a checklist note in `plans/notes/`. The M7 release gate needs both smokes with their evidence: the bench log, and the author's report with build id and firmware.
- **Preview cast log** (owner, 2026-11-28): the tester uses casting in normal listening on the M6b preview build, and reports problems before the release. A preview build keeps a cast log beside its other logs, scrubbed as §5.7 requires (no tokens, user, session or queue ids, no device address; the device's name only). It records per cast: start and stop and who started it, every `resultCode` other than 0, server errors, socket losses and reconnects, each token renewal and the device's next status, and, after *Leave it playing* or a quit, what the next start's reattach found (still playing, its progress, or stopped, with the time since the quit). Settings → Playback → TIDAL Connect has *Copy cast report*: the last 7 days of that log, summarised, for the tester to paste into the issue. Release builds keep the log off unless the user turns it on (owner, 2026-11-28).

## 9. Probe 2: a gate before the M6b plan

The WiiM run covered create, load, play, pause, next and end. TC-D1, TC-D2 and TC-D3 also rely on
calls no device has answered. Probe 2 is the same tool (`tools/connect-probe`, a new `connect-probe-2`
pre-release, built and published only with the owner's OK), run by the issue author.

| # | Checks | Needed by | If it fails |
|---|---|---|---|
| P1 | `PUT` append / prepend, `PATCH` move, `DELETE` item with an `If-Match` chain, then `refreshQueue`; the current track keeps playing and `next` reaches the moved item | TC-D1 | Re-create the queue and re-load on every edit (§5.3's fallback path, always); if that gaps audibly, a read-only queue while casting |
| P2 | `selectQueueItem` to a later item and to the current one (restart); `previous`; `seek`; `setRepeatMode` | §5.2 | Use the device's `next` / `previous` and accept its rules |
| P3 | `setVolume` steps (0.05) and their report latency; `setMute` | §5.4 volume, sleep fade | Coarse slider; sleep timer pauses without a fade |
| P4 | Mid-cast, send `updateServerInfo` with a newly refreshed access token: `resultCode 0`, no server error, playback and a following `next` continue | TC-D2 | Re-load the queue with the new token at each refresh; if that also fails, the refresh-token question goes back to the owner |
| P5 | **The control.** Load a long queue at low volume, drop the socket with no `endSession`, and send no updates. Every 30 min reconnect with `startSession` and read `joined`, player state and progress, then drop again, until OxiTide's token has expired plus 30 min | TC-D3 *Leave it playing*, TC-D11, TC-D2's weight | The device stops early or errors: the quit dialog offers only *Stop* / *Cancel*, and reattach becomes "the device stopped" cleanup. The device plays on past expiry: TC-D2's upkeep is hygiene, and TC-D3's text says "until you stop it" |

**Refreshing in P4.** The released probe promises to read OxiTide's login read-only. P4 needs a
fresh token, and there are two ways to get one. The owner picks before probe 2 is built:
- **(a) OxiTide refreshes.** OxiTide stays open and refreshes, and the probe re-reads the keyring. The promise holds, but OxiTide only refreshes after a rejected request, so the probe would need a way to trigger one.
- **(b) The probe refreshes.** It refreshes the way OxiTide does and saves the result back, with OxiTide closed and the tester told first.

P5 needs a run of at least the token's remaining lifetime, about 4 h or more. Like the first run,
the log is scrubbed, and the tester sends it.

**Changed by the owner, 2026-11-28: a short probe 2, the long questions answered in a preview.**
Five hours is too much to ask of a volunteer. The probe 2 the tester runs takes about 15 minutes and needs
nothing from them: P1, P2, P3, a short P5 (the device on its own for 8 minutes, checked at 4 and 8), then P4
on the **same** access token (it checks that the device accepts `updateServerInfo` at all, not a renewal).
Neither "Refreshing in P4" option is needed. The questions this leaves open (does the device play past
OxiTide's token expiry, does `updateServerInfo` with a renewed token keep it streaming) are answered during
the tester's normal listening on the M6b preview build, through its cast log (§8, "Preview cast log"). Until
then the design assumes the unknown answer: TC-D2's upkeep runs on every cast, and *Leave it playing* says the
device "may stop after a while" (TC-D3). The full P5 survives as the probe's opt-in long mode, for anyone who
wants to run it.

## 10. Risks

- **TIDAL's private protocol:** login policy (`switch_client` for OxiTide's client id) or the queue API can change at any time. `cloud-queue-v2` is flagged in TIDAL's own bundle [code]. Mitigations: the fake receiver and recorded fixtures keep the code testable, §5.7 shows a clear failure, and the feature is self-contained, so 2.0 can ship with it off.
- **One device, one firmware:** other receivers (Bluesound, NAD, Denon/HEOS, Cambridge…) may differ in autoplay, reporting cadence or queue handling. The 3 s `play` fallback and the index re-sync are the generic guards; more devices need more testers.
- **Testers:** the owner relies on one volunteer for hardware evidence. Probe 2 and the device smoke are on their schedule.
- **Scope pressure on 2.0:** M6b depends on no other milestone and nothing depends on it (V2-D43). If probe 2 or the smokes stall, it moves to 2.1 with a one-line change.

## 11. Open points

1. ~~Probe 2 results (P1–P5) and the fallbacks they trigger.~~ Run on the WiiM 2026-11-29 (the M6b plan, "Probe 2
   on the WiiM"): P1, P2, P4 and the short P5 passed; P3's `setVolume` / `setMute` were accepted and applied but not
   reported back, so the slider stays optimistic and §5.4's "the device's reports move the slider" holds only for
   the reports a device sends. No §9 fallback is triggered.
2. ~~The default for "Show Connect devices".~~ Decided 2026-11-28: off until turned on (TC-D9).
3. ~~Whether the casting banner is enough, or the player bar's quality line should also read "<device> · TIDAL".~~ Decided 2026-11-28: the bar keeps the song and shows "<device> · <tier>" (§5.4's table). The exact look is settled at UI review, next to a screenshot of TIDAL's own app while it casts (asked of the tester).
