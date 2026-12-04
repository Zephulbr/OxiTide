//! The app's engine listeners run on a thread of their own (issue #20).
//!
//! The engine calls its listeners on the thread that emits, most often the
//! playback worker between two writes to the output ring. App listeners can
//! wait: the tray tooltip waits for the main thread, the output picker's
//! listener takes the config lock. A wait longer than the ring (~200 ms)
//! was a gap in the audio. Here the engine gets one listener that only queues
//! the event, and `oxitide-events` runs the app's listeners in the order the
//! engine emitted.
//!
//! A retired engine (`Engine::shutdown`) clears its listeners, which closes
//! the queue. Events it queued before then are dropped, not delivered, so a
//! replaced engine still never reaches the UI or the integrations.
//!
//! A listener that records when something happened (the perf session) uses
//! [`Relay::add_timed`]: it gets the moment the engine emitted, not the later
//! one at which `oxitide-events` reached it.

use std::sync::mpsc;
use std::sync::Arc;
use std::time::Instant;

use oxitide_audio::engine::{Engine, EngineEvent};

type AppListener = Box<dyn Fn(EngineEvent, Instant) + Send>;

/// The app's listeners for one engine, collected before [`Relay::start`].
#[derive(Default)]
pub struct Relay {
    listeners: Vec<AppListener>,
}

impl Relay {
    pub fn add(&mut self, listener: impl Fn(EngineEvent) + Send + 'static) {
        self.listeners
            .push(Box::new(move |event, _emitted| listener(event)));
    }

    /// [`Relay::add`] for a listener that also needs when the engine emitted.
    pub fn add_timed(&mut self, listener: impl Fn(EngineEvent, Instant) + Send + 'static) {
        self.listeners.push(Box::new(listener));
    }

    /// Subscribe to `engine` and start delivering on `oxitide-events`.
    pub fn start(self, engine: &Engine) {
        let retired = engine.clone();
        self.start_with(
            |forward| engine.subscribe(forward),
            move || retired.is_shut_down(),
        );
    }

    /// [`Relay::start`] over any event source: `subscribe` registers the
    /// forwarding listener, `retired` says the source has shut down.
    fn start_with(
        self,
        subscribe: impl FnOnce(Arc<dyn Fn(EngineEvent) + Send + Sync>),
        retired: impl Fn() -> bool + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel::<(EngineEvent, Instant)>();
        let listeners = self.listeners;
        let spawned = std::thread::Builder::new()
            .name("oxitide-events".into())
            .spawn(move || {
                // Ends when the source drops the forwarding listener.
                for (event, emitted) in rx {
                    if retired() {
                        continue;
                    }
                    for listener in &listeners {
                        listener(event.clone(), emitted);
                    }
                }
            });
        if let Err(e) = spawned {
            tracing::error!("engine events have no thread ({e}); the app will not see playback");
            return;
        }
        subscribe(Arc::new(move |event| {
            let _ = tx.send((event, Instant::now()));
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Barrier, Mutex};
    use std::time::{Duration, Instant};

    type Forward = Arc<dyn Fn(EngineEvent) + Send + Sync>;

    fn position(ms: u64) -> EngineEvent {
        EngineEvent::Position {
            position_ms: ms,
            duration_ms: 1_000,
            lead_ms: 0,
        }
    }

    fn ms_of(event: &EngineEvent) -> u64 {
        match event {
            EngineEvent::Position { position_ms, .. } => *position_ms,
            _ => u64::MAX,
        }
    }

    fn wait_until(what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !done() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// A listener that blocks must not hold the emitting thread (the playback
    /// worker): the emit returns at once, and every listener still sees every
    /// event, in order.
    #[test]
    fn a_blocked_listener_never_holds_the_emitter() {
        let gate = Arc::new(Barrier::new(2));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut relay = Relay::default();
        {
            let gate = gate.clone();
            relay.add(move |event| {
                if ms_of(&event) == 0 {
                    gate.wait();
                }
            });
        }
        {
            let seen = seen.clone();
            relay.add(move |event| seen.lock().unwrap().push(ms_of(&event)));
        }
        let forward: Arc<Mutex<Option<Forward>>> = Arc::default();
        let slot = forward.clone();
        relay.start_with(move |f| *slot.lock().unwrap() = Some(f), || false);
        let emit = forward.lock().unwrap().clone().unwrap();

        let started = Instant::now();
        for ms in 0..5 {
            emit(position(ms));
        }
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "the emitter waited for a blocked listener: {:?}",
            started.elapsed()
        );
        assert!(
            seen.lock().unwrap().is_empty(),
            "the first listener holds the line"
        );
        gate.wait();
        wait_until("every event", || seen.lock().unwrap().len() == 5);
        assert_eq!(*seen.lock().unwrap(), vec![0, 1, 2, 3, 4]);
    }

    /// A timed listener gets the moment of the emit, not the later one at which a
    /// blocked listener ahead of it let `oxitide-events` reach it.
    #[test]
    fn a_timed_listener_sees_when_the_engine_emitted() {
        let gate = Arc::new(Barrier::new(2));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut relay = Relay::default();
        {
            let gate = gate.clone();
            relay.add(move |_| {
                gate.wait();
            });
        }
        {
            let seen = seen.clone();
            relay.add_timed(move |_, emitted| seen.lock().unwrap().push((emitted, Instant::now())));
        }
        let forward: Arc<Mutex<Option<Forward>>> = Arc::default();
        let slot = forward.clone();
        relay.start_with(move |f| *slot.lock().unwrap() = Some(f), || false);
        let emit = forward.lock().unwrap().clone().unwrap();

        let before = Instant::now();
        emit(position(0));
        let after = Instant::now();
        std::thread::sleep(Duration::from_millis(100));
        gate.wait();
        wait_until("the timed listener", || !seen.lock().unwrap().is_empty());
        let (emitted, reached) = seen.lock().unwrap()[0];
        assert!(before <= emitted && emitted <= after, "stamped at the emit");
        assert!(
            reached.duration_since(emitted) >= Duration::from_millis(100),
            "reached only after the blocked listener"
        );
    }

    /// Events still queued when the engine retires are dropped.
    #[test]
    fn a_retired_engine_delivers_nothing_more() {
        let gate = Arc::new(Barrier::new(2));
        let retired = Arc::new(AtomicBool::new(false));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut relay = Relay::default();
        {
            let gate = gate.clone();
            let seen = seen.clone();
            relay.add(move |event| {
                let ms = ms_of(&event);
                seen.lock().unwrap().push(ms);
                if ms == 0 {
                    gate.wait();
                }
            });
        }
        let forward: Arc<Mutex<Option<Forward>>> = Arc::default();
        let slot = forward.clone();
        let flag = retired.clone();
        relay.start_with(
            move |f| *slot.lock().unwrap() = Some(f),
            move || flag.load(Ordering::SeqCst),
        );
        let emit = forward.lock().unwrap().take().unwrap();
        emit(position(0));
        emit(position(1));
        emit(position(2));
        wait_until("the first event", || !seen.lock().unwrap().is_empty());
        retired.store(true, Ordering::SeqCst);
        gate.wait();
        drop(emit);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(*seen.lock().unwrap(), vec![0]);
    }
}
