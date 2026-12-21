# OxiTide casting test (TIDAL Connect), for issue #11

- **Date:** 2026-11-30
- **Status:** Open. Written for issue #11's author, to run with the casting preview linked from the issue (plan
  `2026-11-28-v2-m6b-connect.md`, T65c, after the owner's bench smoke `2026-11-30-v2-m6b-cast-bench-smoke.md`).
  The owner copies it into the issue as it stands; nothing in it needs the source code. The owner has no Connect
  hardware: the device-only items (audio, volume, a stop at the device, another app taking it over, the device
  powered off, how long it plays on its own, and, optionally, a switch between two devices) are checked only here.

Thank you for testing again. This build of OxiTide can play your queue on a TIDAL Connect device (your WiiM Pro),
the way the TIDAL app's "play on" does. It is a preview: it has its own name (**OxiTide Preview**), its own
settings and its own sign-in, so it does not touch your normal OxiTide. You can run both, one at a time.

It takes about 30 minutes, plus the optional checks at the end. Nothing here asks for your password, your TIDAL login details or any token, and the
log you send back holds none of them: it names your device but not its address, and has no account or session ids.

## Before you start

1. Install the preview from the link in the issue and start it. Sign in to TIDAL when it asks (it is a separate
   sign-in from your normal OxiTide). The preview signs in by copy and paste: your browser opens TIDAL's login
   page; after you log in, TIDAL shows a page that may look like an error ("Oops"). That is expected: copy the
   whole address from the browser's address bar and paste it into OxiTide Preview's sign-in box. (Your normal
   OxiTide keeps its automatic sign-in; the preview leaves `tidal://` links alone so it never takes them over.)
2. Make sure the WiiM is on and on the same network as the PC, and nothing else is playing on it.
3. Turn the **cast log** on (it should already be on in this preview): **Settings → Connections → TIDAL Connect →
   Keep a cast log** (in previews up to 2.0.0-3 it is under **Settings → Playback**). It writes a small file, `oxitide-preview-cast.jsonl`, in OxiTide Preview's logs folder
   (**Settings → Open logs folder**, or paste `%APPDATA%\OxiTide Preview\logs` into File Explorer's address bar).
4. Queue some music from TIDAL: an album or a playlist of 20 tracks or more is ideal.

For each step below, note **OK** or what went wrong (what you did, what you saw or heard, roughly when). A short
line is enough.

## The short path

1. **Find the device.** Click the quality badge in the player bar (bottom of the window). Under **TIDAL Connect**,
   click **Show Connect devices**. Windows may ask whether OxiTide may use the network: choose **Private
   networks**. Within a few seconds the WiiM should appear. *Did Windows ask? Did the WiiM appear, and how fast?*
2. **Cast.** Start playing a track on the PC, then click the WiiM in that list. The music should move to the WiiM
   at the same track and about the same place, and the PC should go quiet. While it starts, the player bar says
   "Starting on WiiM Pro…"; then, right of the play buttons, a chip shows the cast mark, "WiiM Pro" (or your
   WiiM's name) and **Stop**. *Did it start, and did it start by itself within a couple of seconds? Any gap or
   error?*
3. **Pause and play** with OxiTide's play button, twice. *Does the WiiM follow, within about a second?*
4. **Skip** to the next track, then use **Previous** once early in a track and once after it has played a while.
   (After 3 seconds, Previous restarts the track; before that it goes back one.) *Does the WiiM follow?*
5. **Seek**: click somewhere in the middle of the progress bar. *Does the WiiM jump there?*
6. **Volume**: move OxiTide's volume slider down and up. *Does the WiiM's volume change? Does the slider jump on
   its own?* Then change the volume **on the WiiM itself** (the WiiM Home app or its remote), and mute and unmute
   it there. *Does OxiTide's slider follow? Does anything odd happen on mute?*
7. **Change the queue** while it plays: right-click a track somewhere in OxiTide → **Play next**; then open the
   queue (the **Queue** button in the player bar) and drag a track to another place, and remove one. Skip to check.
   *Does the WiiM play the next tracks in the new order?*
8. **Stop.** Click **Stop** in that chip. The WiiM should stop, and OxiTide keeps the queue paused where the WiiM
   was. *Did it?*
9. **Quit while casting.** Cast again (step 2), then quit OxiTide (right-click its tray icon → Quit). It asks what
   to do: choose **Stop playback on …**. *Did the WiiM stop, and did OxiTide close?*

## The device's side

These need your device: we cannot test them without it. Please do 10 and 11 in this order: the cast report
records a detail of each (a line `cast_stopped` with `device_ended` and a `suspended` value), and the order tells
us which is which. You don't need to read it; it is in the report you send back.

10. **A stop on the WiiM.** Cast again. Then stop playback **from the WiiM's side** (the WiiM Home app, or its
    remote: a real stop, not pause). OxiTide should say casting ended on the device ("… ended on the device.
    Playback is paused on this computer.") and keep the queue paused. *What did OxiTide say?*
11. **Another app takes the WiiM over.** Cast again, and this time **start something else on the WiiM from another
    app** (the TIDAL app on your phone, or Spotify, AirPlay…). OxiTide should show the same kind of message and
    keep the queue paused. *What did OxiTide say?*
12. **The WiiM switched off.** Cast again, then switch the WiiM off (its power button, or unplug it) while it plays.
    OxiTide should show "Reconnecting to …" for about 20 seconds, then say it lost the connection and keep the
    queue paused. *What did it say, and roughly when?* Switch the WiiM back on and wait until it is ready again.
13. **Leave it playing.** Cast again, quit OxiTide, and choose **Leave it playing**. Let the WiiM play for a few
    minutes (longer is better: tell us how long it kept playing, and whether it stopped by itself). Start OxiTide
    again: it should ask "Still playing on …?". Choose **Reconnect**. *Did OxiTide pick up the WiiM's track and
    position without restarting it?* Then **Stop** in the chip.

## Optional

Only if you have the time (or the hardware); skip them otherwise.

14. **The end of the queue.** Turn repeat off, skip to the last track of the queue (or queue just one or two short
    tracks), cast, and let it play to the end. *Does OxiTide show the queue ended (paused at the end) rather than
    an error? Does the WiiM stop?*
15. **Two devices** (only if you have a second TIDAL Connect device on the same network). While casting to the WiiM
    and playing, open the device list again and click the other device. The WiiM should stop, and the other device
    should start at the same track and about the same place, **playing**, with no music from the PC in between.
    Then pause, and switch back to the WiiM: it should load the track **paused** at that place. *Did both
    switches work? Which device is the second one (make and model)?*

## What to send back (in issue #11)

1. Your notes: the step numbers and OK or what went wrong.
2. The **cast report**: **Settings → Connections → TIDAL Connect → Copy cast report**, then paste it into the issue.
   It is plain text; you can read it before sending.
3. If something failed, also attach the file `oxitide-preview-cast.jsonl` from the logs folder (step 3 of
   *Before you start*). It holds the same kind of lines as the report.
4. Your WiiM's firmware version (WiiM Home app → device settings). The preview's version is already at the top of
   the cast report.

Please don't send screenshots of Settings → Sources or anything showing your account, and no other log files
unless asked: they are not needed for this.

If you keep using the preview for casting in your normal listening over the next days, it keeps the cast log
going, and a report after a week or so helps too (especially: did the WiiM ever stop by itself after a long time,
and did OxiTide show any message you did not expect).
