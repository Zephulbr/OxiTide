# oxitide-connect-probe

Throwaway spike tool for issue #11 (TIDAL Connect). The first probe (`cast`)
answered **does a TIDAL Connect receiver (e.g. a WiiM) accept a session
started with OxiTide's login?** (yes, on a WiiM Pro). Probe 2 (`probe2`) checks
the device calls the casting design rests on (spec
`docs/superpowers/specs/2026-11-25-oxitide-tidal-connect-design.md` §9, plan
`2026-11-28-v2-m6b-connect.md` T54). Findings live in
`docs/superpowers/plans/notes/2026-11-23-tidal-connect-sender-spike.md`.

It is a standalone crate (its own `[workspace]` and `Cargo.lock`), outside the
root workspace and its CI gates. Windows only, like the test it was built for.

Double-clicking the exe asks which test to run: `1` is the first probe,
`2` (or Enter alone) is probe 2.

## What `probe2` does

It runs **several hours** (the login's remaining lifetime plus about 40
minutes; with a fresh login that is about 5 hours) and asks for one action in
the middle. It keeps every promise of the first probe (below): it only reads
OxiTide's login, trusts only TIDAL's Connect CA and sends nothing on a bad
chain, ends the session and deletes its cloud queues on every exit path, and
writes a scrubbed log.

Order: **P1, P2, P3, P5, the restart, P4** (owner decision, 2026-11-28).

1. **P1, queue edits** (about 2 min). A cloud queue of six tracks (`T1`–`T6`)
   is loaded and plays `T1`. Then four edits, each sent with `If-Match: <last
   ETag>` and followed by `refreshQueue {queueId}`: `PUT items` append `T7`
   after the playing item, `PUT items` prepend `T8` before `T4`, `PATCH items`
   move `T5` after the playing item, `DELETE items/{uid}` for `T2`. After each
   it reads the queue back, compares the order with what it expected, and
   checks that the current track kept playing. Then `next`, which must reach
   `T5`, the moved item.
2. **P2, transport** (about 1 min). `selectQueueItem` to a later item, then to
   the current one (does it restart?), `previous`, `seek`, and
   `setRepeatMode` off / all / one, each with its `resultCode` and the
   following status.
3. **P3, volume** (about 1 min). `setVolume` from the lower of the starting
   volume and 10 %, two 0.05 steps up and two down, with the time until the
   device reports each level; `setMute` on and off; then the starting volume
   is restored.
4. **P5, the device on its own** (until 30 minutes after OxiTide's login
   expires). A long queue (up to 100 tracks, repeat all) is loaded at 10 % or
   lower, then the probe drops the connection without `endSession` and sends
   nothing. Every 30 minutes it reconnects with `startSession`, logs
   `joined`, the player state, current item and position, and drops again. The
   console shows a countdown. The probe asks Windows to keep the PC awake;
   the intro still asks the tester to turn sleep off (a closed lid or Sleep
   wins). After a sleep the overdue check runs at once and the gap is logged.
   Each check also re-reads the keyring (read-only) and notes if OxiTide
   renewed the login meanwhile (it should stay closed).
5. **The restart.** The probe asks the tester to start OxiTide and wait for
   its Home page (OxiTide's startup renews the expired login), then press
   Enter. It re-reads the keyring and continues only when the token changed
   (and works for the same account); Enter checks again, `skip` ends the run
   without P4.
6. **P4, the renewed token** (about 1 min). Reconnect, `updateServerInfo`
   with both server infos rebuilt from the renewed access token (no refresh
   token, as in `loadCloudQueue`); its `resultCode` and any
   `notify*ServerError` in the next 10 s; then `next`, which must move on and
   play with no server error for 20 s.
7. **Cleanup.** The starting volume is restored, `endSession
   {stopCasting: true}` is sent (after a reconnect if P5 had dropped the
   connection), and every cloud queue left is deleted with the freshest login
   OxiTide has saved. Ctrl+C, Ctrl+Break and closing the window take the same
   path at any point, including during P5's waits and the restart prompt.

Every step logs one verdict line, `VERDICT P1 append: ok (...)` or
`VERDICT P1 append: fail: ...`, and the run ends with a Markdown summary table
(one row per step, each P5 check included; `not reached` for steps an early
stop skipped) to paste into the issue.

The log goes to `connect-probe2-<time>.log`. On top of the first probe's
scrubbing it labels cloud queue ids (`<queue-1>`), queue item ids
(`<q1:T5>`), the device session id and any renewed token (`<token-2>`);
repeated status reports with the same state are counted instead of logged
(a WiiM sends one every 0.5 s while playing).

Message shapes for P2–P4 are TIDAL desktop 2.48.0's (`setVolume {level}`,
`setMute {mute}`, `seek {position}`, `selectQueueItem {mediaInfo, policy:
{canNext, canPrevious}}`, `refreshQueue {queueId}`, `updateServerInfo
{contentServerInfo, queueServerInfo}`). `setRepeatMode` sends the queue API's
`off` / `all` / `one`, as `loadCloudQueue` does; TIDAL's own values come from
its web bundle, so a non-zero `resultCode` there is itself a finding.

## What `cast` does

1. Reads OxiTide's saved login from Credential Manager (service `oxitide`, user
   `tidal`). **Read-only**: it never refreshes or writes the login; with less
   than 15 minutes left it stops and asks you to open OxiTide first.
2. Finds the device over mDNS (`_tidalconnect._tcp`), or takes `--device`.
3. Creates a three-track cloud queue on `connectqueue.tidal.com`.
4. Opens `wss://` to the device and verifies its certificate against TIDAL's
   Connect CA (name check off, as TIDAL's own controller does). **On failure it
   sends nothing** and logs the presented chain.
5. `startSession` → `loadCloudQueue` (access token only, no refresh token, as
   TIDAL desktop sends it) → play if needed → `pause` → `play` → `next` →
   `endSession`.
6. Deletes the cloud queue. Ctrl+C, Ctrl+Break and closing the console window
   still send `endSession` first (a receiver otherwise keeps the session), then
   delete the queue. `OXITIDE_PROBE_INTERRUPT_AFTER=<seconds>` fires the same
   interrupt on a timer, for testing that path (probe 2 too).

Discovery waits up to 20 s (time for the first-run Windows Firewall prompt)
and finishes 3 s after the first device appears.

The log goes to `connect-probe-<time>.log` in the current folder (next to the
exe when double-clicked). Every line is scrubbed (token, user id, session ids,
the cloud queue id, JWTs, country code, also inside nested error JSON) and
device messages are
logged through an allowlist, so it can be pasted into a public issue. It does
show the device's name and LAN address.

## Building the tester's exe

Build from a clean checkout of the committed branch, so the exe matches the
source exactly, and remap the build paths: panic messages embed dependency
source paths, which otherwise carry the builder's Windows user folder.

```powershell
$env:RUSTFLAGS = "-C target-feature=+crt-static " +
  "--remap-path-prefix=$env:USERPROFILE\.cargo\registry\src=/cargo/src " +
  "--remap-path-prefix=$env:USERPROFILE\.rustup=/rustup " +
  "--remap-path-prefix=$((git rev-parse --show-toplevel) -replace '/', '\')=/oxitide"
cargo build --release --locked   # target\release\oxitide-connect-probe.exe
```

One exe carries both probes (the double-click menu picks); the
`connect-probe-2` pre-release is this build from `spike/connect-probe-2`,
published only with the owner's OK.

`RUSTFLAGS` replaces the `rustflags` in `.cargo/config.toml`, hence the
repeated `+crt-static`. The static C runtime means the exe needs no Visual C++
redistributable (only Windows system DLLs). It is unsigned:
SmartScreen will warn on first run.

## Commands

```
oxitide-connect-probe                      # asks: 1 = cast, 2 = probe2; waits for Enter at the end
oxitide-connect-probe cast [--device NAME|HOST:PORT] [--tracks ID,ID,ID] [--quality Q]
oxitide-connect-probe probe2 [--device NAME|HOST:PORT] [--tracks ID,...(8 or more)] [--quality Q]
oxitide-connect-probe discover [--seconds N]
oxitide-connect-probe tls-check HOST:PORT  # certificate only, sends nothing
```

The tester's run of probe 2 is a double-click and `2` (or
`oxitide-connect-probe probe2` from a terminal), with OxiTide signed in and
then closed. It needs at least 15 minutes left on the login, like `cast`.

Developer-only: `bench-host [--port 9000]`, `mdns-selftest` (advertises and
finds a dummy service in-process) and `discover --service-type <type>` (checks
that multicast from other hosts arrives, e.g. `_googlecast._tcp.local.`).
For a bench run of probe 2: `--p5-minutes N` (P5's length instead of "expiry
plus 30 min"), `--p5-every N` (minutes between P5 checks, default 30) and
`--p4-same-login` (the restart accepts an unchanged login, so P4 runs without
waiting for an expiry), e.g.
`cargo run -- probe2 --device 127.0.0.1:2019 --p5-minutes 3 --p5-every 1 --p4-same-login`.

## Local bench (no hardware)

TIDAL desktop ships a real Connect receiver, `tidal_connect_application.exe`
(`%LOCALAPPDATA%\TIDAL\app-*\resources\app.asar.unpacked\resources\win\`). It
holds a TIDAL-issued certificate and listens on `:2019` (TLS, controllers) and
`:9000` (plain, its host). TIDAL desktop must be closed (it runs its own copy).

```powershell
$exe = Get-ChildItem "$env:LOCALAPPDATA\TIDAL" -Recurse -Filter tidal_connect_application.exe | Select-Object -First 1 -ExpandProperty FullName
Start-Process $exe -WindowStyle Hidden            # receiver
cargo run -- bench-host                           # stand-in host (another terminal)
cargo run -- cast --device 127.0.0.1:2019         # the probe
```

The binary crashes at the end of some sessions; restart it between runs, and
stop it when done (it keeps the ports otherwise). It is TIDAL's proprietary
software: use it for local testing only, never ship it.
