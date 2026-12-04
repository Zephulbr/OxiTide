# V2: carrying the issue #20 audio fixes into release/2.x

**Status:** Merged, smoke open. The forward merge of `release/1.x` through v1.1.14 (2026-12-04)
did the code items below; the owner's Windows smoke at the end is still to run. Written against
`release/2.x` at `342a8870`.

Issue https://github.com/Zephulbr/OxiTide/issues/20 reports audio blips every minute or two on
busy Windows machines, on shared WASAPI and ASIO alike. The official TIDAL client does not have
them. The reporter's 1.1.11 diagnostics showed 0 underruns, so the ring never ran dry: the WASAPI
pump woke too late for its ~10 ms device buffer. 2.x has the same output path and more work
running beside playback (analysis, library scans, cast), so it can have the same blips. The
merge alone does not finish the fix, for the reasons below.

## What 1.x changed (v1.1.12)

- **`oxitide-audio/src/thread_priority.rs`.** `raise(AudioThread)` registers the calling thread
  with MMCSS and reverts it when its guard drops:
  - the WASAPI pump (`oxitide-wasapi`) as "Pro Audio";
  - the playback worker (`oxitide-worker`) as "Audio".
  Where MMCSS refuses, each gets a raised thread priority instead (time-critical for the pump,
  highest for the worker). Linux is unchanged. The decode thread stays at normal priority.
- **Shared WASAPI device buffer.** It is now `SHARED_BUFFER_PERIODS` (4) periods, about 40 ms,
  instead of one.
- **`oxitide-app/src/engine_events.rs` (`Relay`).** The engine runs its listeners on the thread
  that emits, mostly the worker between ring writes, and a listener that waits (the tray
  tooltip waits for the main thread) held up the ring's feeder. `build_player` now registers the
  app's listeners with `relay.add`. The relay's one engine listener only queues the event, and
  an `oxitide-events` thread runs the app's listeners in order. It drops events that a retired
  engine queued (`Engine::is_shut_down`).
- **Device-gap counting.** In shared mode, `DryWatch` counts a pump wake that finds the device
  buffer empty for longer than its length. The count goes into the same underrun count, so
  Copy diagnostics shows it, and the log warns "shared output ran dry" at most every 10 s.
- The rules are in 1.x's `docs/agents/audio.md`, under "Feeding the device on time", and
  `docs/agents/app-shell.md` (engine listeners). Both arrive with the merge.

## The forward merge (do these, not just the conflict)

- [x] **`build_player` (`commands.rs`, around lines 2245–2430) will conflict.** Move every 2.x
      `engine.subscribe` there onto the relay, not only the ones 1.x already had:
      - the Local source's listener (`LocalSource::playback_event`, the AutoMix measure window);
      - the cast error branch;
      - the device-caps recorder;
      - the perf session's `session.engine_event` (S16).
      Then call `relay.start(&engine)` before `engine.set_perf_hook`. Keep the 2.x version in
      `Cargo.toml` (`docs/release.md`, "Branches").
      *Done:* the relay is made before the Local block, so all six app listeners are on it;
      `build_player` has no `engine.subscribe` left. `Cargo.toml` keeps `2.0.0-3`.
- [x] **AutoMix measure window.** The Local source now hears events a little later, on
      `oxitide-events` instead of the worker. Check that the window it loads is still in place
      before the worker asks for the measures at a transition. The T43 end-to-end test
      (`analysis/e2e.rs`) uses `engine.subscribe` directly, so it does not cover this path.
      Add a relay-path check if it can race.
      *Checked, no relay-path test:* `playback_event` takes only short in-memory locks
      (`PlaybackWatch`, `MeasureCache::want`) and wakes the helper, which loads the window from
      `local.db` on its own thread. That load was already asynchronous to the worker, so a
      queue change just before a transition could already miss it, and a track without loaded
      measures is measured live. The relay only lengthens that existing window; it adds no new
      outcome. The smoke's AutoMix line below covers the normal case.
- [x] **Perf timestamps.** If `perf::session().engine_event` stamps events when they arrive,
      the relay hop shifts them. Either stamp in the relay's engine listener, or keep that one
      listener on `engine.subscribe`, with a comment that it must never block.
      *Done, stamped in the relay:* the listener writes and flushes a file, so it could not
      stay on the worker. The relay queues each event with the time the engine emitted it, and
      `Relay::add_timed` hands that time on; `PerfSession::engine_event` writes it as `t_ms`.
      Test: `engine_events::a_timed_listener_sees_when_the_engine_emitted`.
- [x] **Leave the direct subscribers in tests alone.** They are deliberate: the `state.rs`
      exit test (a stalled subscriber holding the engine's listeners lock), the cast
      `controller_tests.rs`, and `analysis/e2e.rs`. The relay rule covers the app's own
      listeners in `build_player`. *Left as they were.*
- [ ] **Two `thread_priority` modules.** 2.x already has `oxitide-app/src/thread_priority.rs`,
      a read-only probe for the S16 perf runs (`app_threads()`). 1.x adds
      `oxitide-audio/src/thread_priority.rs`, which raises priorities. The paths differ, so
      there is no file conflict, but the names are easy to confuse. Consider renaming the app
      one (for example `thread_probe.rs`) in the merge.
      *Not renamed in the merge,* to keep it to merge work; `audio.md` ("New threads") warns
      about the two names. A rename can follow on its own.
- [ ] **The S16 perf records will change.** `app_threads()` sees every `oxitide-*` thread, so
      `oxitide-wasapi` and `oxitide-worker` now read as raised. `check.mjs`'s priority budgets
      read only `oxitide-readahead` and the analysis job, so nothing should fail. Note the shift
      in the next corpus anyway.

## Rules for V2 work from now on

- **New threads that feed the device.** A new output backend, or a thread that hands audio to
  the device or fills the ring, calls `crate::thread_priority::raise` with the right role.
  Cast's report loop (`oxitide-cast-reports`), the beat and AutoMix workers, and the read-ahead
  do not feed the device, so they stay at normal priority.
- **Background work stays low.** The analysis job already runs in background mode (CPU −4, I/O
  very low; M6 T47, `app-shell.md`). Never raise library scans, tag health or mixes. Put new
  heavy background work in background mode too. With the worker on MMCSS, such work competes
  with playback mainly at the disk, which S16 measures.
- **App listeners go on the relay**, never `engine.subscribe`, in `build_player` or anywhere
  else in the app shell. A listener on the relay may block without hurting playback, but it
  delays the listeners behind it.
- **Larger shared buffer.** Code that lines up with what is audible (CatJam's output lead, the
  level tap and meters, cast handoff and drain timing) must use `queued_ms`. That includes the
  device buffer through its negotiated size, so it should stay right. Do not hard-code 10 ms
  anywhere.

## Smoke after the merge (Windows, owner)

- [ ] Shared WASAPI, TIDAL playback, 20 minutes or more with the machine busy (a build, a
      browser with many tabs). Expect no blips and "Underruns this session: 0" in Copy
      diagnostics.
- [ ] The same with Local source playback while an analysis job and a library scan run.
- [ ] An AutoMix transition between two analysed Local tracks still uses the stored measures
      (`stored_end` / `stored_start` in the log).
- [ ] CatJam and the Rack meters still line up with the audio in shared mode.
- [ ] Start and stop a cast, then play locally again. Expect no stuck events, and the UI
      follows the active engine.
