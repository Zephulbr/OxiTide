//! Casting: the `Renderer` trait the engine's renderer mode drives (TIDAL
//! Connect, spec `2026-11-25-oxitide-tidal-connect-design.md` §5.2, TC-D5).
//!
//! While a renderer is attached (`Engine::start_render`), the engine keeps the
//! queue, the current index, shuffle and repeat, and keeps emitting `State`,
//! `NowPlaying` and `Position`; transport goes to the renderer instead of the
//! decode/output worker, and the renderer's reports become those events.
//!
//! **Indexes.** Every index in this module is an index into the *engine's*
//! queue (Local items included), as of a queue revision (`queue_rev`). The
//! engine never sees cloud ids: the renderer keeps the map between engine
//! indexes and its own item ids, rebuilt from each `queue_changed`. A report
//! names the item by [`RenderItem`] (index, revision, track); when the revision
//! is no longer the engine's, the engine finds the same track nearest that
//! index instead.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

use oxitide_core::TrackRef;

use crate::queue::{QueueItem, RepeatMode};

/// The device a cast plays on, as `PlaybackState.cast` shows it.
#[derive(Clone, PartialEq, Eq, serde::Serialize)]
pub struct CastInfo {
    /// The device's own name (its mDNS `fn`), shown as "Playing on <name>".
    pub device_name: String,
    /// The device's stable id (its mDNS TXT `id`).
    pub device_id: String,
}

/// The id is left out: logs may name the device but never carry its id
/// (spec §5.7), and `PlaybackState` derives `Debug`.
impl std::fmt::Debug for CastInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CastInfo")
            .field("device_name", &self.device_name)
            .finish_non_exhaustive()
    }
}

/// Whether the device can play `item`: TIDAL tracks only (TC-D4). Local
/// items stay in the engine's queue and the device plays past them.
pub fn is_castable(item: &QueueItem) -> bool {
    item.track_id.tidal_id().is_some()
}

/// The engine's queue as the renderer sees it: the whole list, Local items
/// included, so indexes are the engine's own.
#[derive(Debug, Clone)]
pub struct RenderQueue {
    /// Shared with the engine's state snapshots (a pointer copy).
    pub items: Arc<Vec<QueueItem>>,
    /// `PlaybackState.queue_rev` of `items`.
    pub rev: u64,
    pub current: Option<usize>,
}

impl RenderQueue {
    /// The items the device plays, with their engine indexes, in play order.
    pub fn castable(&self) -> impl Iterator<Item = (usize, &QueueItem)> {
        self.items
            .iter()
            .enumerate()
            .filter(|(_, item)| is_castable(item))
    }

    /// `index` as a [`RenderItem`] of this revision.
    pub fn item(&self, index: usize) -> Option<RenderItem> {
        self.items.get(index).map(|item| RenderItem {
            index,
            rev: self.rev,
            track_id: item.track_id.clone(),
        })
    }
}

/// One entry of the engine's queue: its index at revision `rev`, and its
/// track, so a report that crosses a queue edit still finds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderItem {
    pub index: usize,
    pub rev: u64,
    pub track_id: TrackRef,
}

/// Where the device was when a cast stopped: `Renderer::stop`'s answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handback {
    pub item: RenderItem,
    pub progress_ms: u64,
}

/// A device that plays the engine's queue.
///
/// The engine calls these from its own threads (a command's caller, or the
/// playback worker for reports and the sleep fade), with engine locks held,
/// so that calls arrive in the order of the engine's state changes. Every
/// call must return at once: never block on the network, never call back
/// into the `Engine`. The renderer owns its async work (a runtime or task
/// set) and reports through the [`ReportSender`] paired with the
/// [`ReportReceiver`] given to `Engine::start_render`.
pub trait Renderer: Send + Sync {
    /// Start playing `queue` from engine index `start` (always a castable
    /// item) at `position_ms`; `play` is whether the PC was playing. The
    /// device's repeat follows with a `set_repeat` right after. The "explicit
    /// play after 3 s without PLAYING" fallback (TC-D13) is the renderer's.
    fn load(&self, queue: &RenderQueue, start: usize, position_ms: u64, play: bool);
    fn play(&self);
    fn pause(&self);
    fn seek(&self, position_ms: u64);
    /// Play `item` from its start (a user's Next / Previous / queue click,
    /// already resolved by the engine's rules). `item` is always castable; a
    /// select of the item already playing restarts it.
    fn select(&self, item: &RenderItem);
    /// The device's 0–1 volume level. Sent at most every 100 ms.
    fn set_volume(&self, level: f32);
    fn set_repeat(&self, mode: RepeatMode);
    /// The queue changed (any edit, shuffle on or off, autoplay's appends,
    /// a new play): mirror it. Called once per new `queue.rev`, in order.
    /// An empty queue (Clear) has `current: None`; the engine pauses the
    /// device after it.
    fn queue_changed(&self, queue: &RenderQueue);
    /// End the cast: `keep_playing` leaves the device playing (TC-D3's *Leave
    /// it playing*), otherwise it stops. Returns the item and progress the
    /// device was last known at, for the engine to resume from on the PC;
    /// `None` keeps the engine's own idea of both. Must not wait for the
    /// device's answer.
    fn stop(&self, keep_playing: bool) -> Option<Handback>;
}

/// What the device reports. Send them through a [`ReportSender`].
#[derive(Debug, Clone, PartialEq)]
pub enum RenderReport {
    /// The device's player state. `progress_ms` moves the shown position;
    /// `duration_ms` is used only when the queue item has no duration.
    Status {
        playing: bool,
        buffering: bool,
        progress_ms: u64,
        duration_ms: u64,
    },
    /// The device started `item` (its own advance, its own buttons, or a
    /// `select`). Send it once per item start, not with every status: the
    /// engine emits `NowPlaying` when its index moves, and for the same index
    /// again only under repeat one (a replay).
    Current(RenderItem),
    /// The device's volume level (0–1), as its status reports it.
    Volume(f32),
    /// The device reached the end of the queue (repeat off).
    Ended,
    /// A failure worth telling the user about. Passed out as
    /// `EngineEvent::Error { code: "cast_<code>", message }`; `message` may
    /// name the device but must carry no token, user, session or queue id,
    /// and no address (spec §5.7), since the engine logs it.
    Error { code: String, message: String },
    /// The device is gone after the renderer's own reconnects. Passed out as
    /// `EngineEvent::Error { code: "cast_lost", .. }`; the app ends the cast
    /// with `Engine::stop_render`. Dropping every `ReportSender` counts as a
    /// `Lost` too.
    Lost,
}

pub(crate) enum Msg {
    Report(RenderReport),
    /// The engine wakes its report loop (a command changed what it waits for,
    /// the cast ended, the engine shut down).
    Wake,
    /// Every `ReportSender` was dropped.
    Closed,
}

struct SenderShared {
    tx: Sender<Msg>,
}

impl Drop for SenderShared {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Closed);
    }
}

/// The renderer's end of the report channel. Clones share it; when the last
/// one is dropped the engine sees a `Lost`.
#[derive(Clone)]
pub struct ReportSender {
    shared: Arc<SenderShared>,
}

impl ReportSender {
    /// Queue `report` for the engine. False once the engine has left this
    /// cast (the receiver is gone); the report is then dropped.
    pub fn send(&self, report: RenderReport) -> bool {
        self.shared.tx.send(Msg::Report(report)).is_ok()
    }
}

/// The engine's end of the report channel, handed to `Engine::start_render`.
/// Reports sent before that wait in the channel.
pub struct ReportReceiver {
    rx: Receiver<Msg>,
    wake: Sender<Msg>,
}

impl ReportReceiver {
    pub(crate) fn waker(&self) -> Waker {
        Waker {
            tx: self.wake.clone(),
        }
    }

    /// The next message; `timeout: None` waits until one comes. A timeout
    /// reads as `Wake`.
    pub(crate) fn recv(&self, timeout: Option<Duration>) -> Msg {
        match timeout {
            // Never disconnected: `self.wake` is a sender.
            None => self.rx.recv().unwrap_or(Msg::Wake),
            Some(timeout) => match self.rx.recv_timeout(timeout) {
                Ok(msg) => msg,
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => Msg::Wake,
            },
        }
    }
}

/// Wakes the engine's report loop; kept by the engine while it casts.
pub(crate) struct Waker {
    tx: Sender<Msg>,
}

impl Waker {
    pub(crate) fn wake(&self) {
        let _ = self.tx.send(Msg::Wake);
    }
}

/// A report channel: the sender goes to the renderer, the receiver to
/// `Engine::start_render`. Unbounded; a device sends about two statuses a
/// second.
pub fn report_channel() -> (ReportSender, ReportReceiver) {
    let (tx, rx) = mpsc::channel();
    let sender = ReportSender {
        shared: Arc::new(SenderShared { tx: tx.clone() }),
    };
    (sender, ReportReceiver { rx, wake: tx })
}

/// Why the engine refused a cast command.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CastError {
    /// The queue holds no TIDAL item (TC-D4); playback stays on the PC.
    #[error("this queue has no TIDAL tracks to cast")]
    NothingToCast,
    #[error("already casting")]
    AlreadyCasting,
    #[error("not casting")]
    NotCasting,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(track: TrackRef) -> QueueItem {
        QueueItem {
            track_id: track,
            title: "t".into(),
            artist: String::new(),
            album: String::new(),
            duration_secs: 1,
            cover: None,
            artist_refs: Vec::new(),
            album_id: None,
            autoplay: false,
            ordinal: None,
        }
    }

    #[test]
    fn only_tidal_items_are_castable_and_keep_their_engine_indexes() {
        let local = TrackRef::new("local", "abc").unwrap();
        let queue = RenderQueue {
            items: Arc::new(vec![
                item(local.clone()),
                item(TrackRef::tidal(1)),
                item(local),
                item(TrackRef::tidal(2)),
            ]),
            rev: 7,
            current: Some(0),
        };
        let castable: Vec<usize> = queue.castable().map(|(index, _)| index).collect();
        assert_eq!(castable, vec![1, 3]);
        assert_eq!(
            queue.item(3),
            Some(RenderItem {
                index: 3,
                rev: 7,
                track_id: TrackRef::tidal(2)
            })
        );
        assert_eq!(queue.item(4), None);
    }

    #[test]
    fn dropping_the_last_sender_reads_as_closed() {
        let (sender, receiver) = report_channel();
        let clone = sender.clone();
        assert!(sender.send(RenderReport::Ended));
        drop(sender);
        assert!(matches!(
            receiver.recv(Some(Duration::from_millis(10))),
            Msg::Report(RenderReport::Ended)
        ));
        assert!(matches!(
            receiver.recv(Some(Duration::from_millis(10))),
            Msg::Wake
        ));
        drop(clone);
        assert!(matches!(receiver.recv(None), Msg::Closed));
    }

    #[test]
    fn a_send_after_the_engine_left_reports_false() {
        let (sender, receiver) = report_channel();
        drop(receiver);
        assert!(!sender.send(RenderReport::Lost));
    }

    #[test]
    fn cast_info_debug_leaves_the_device_id_out() {
        let info = CastInfo {
            device_name: "Living room".into(),
            device_id: "secret-id".into(),
        };
        let shown = format!("{info:?}");
        assert!(shown.contains("Living room"));
        assert!(!shown.contains("secret-id"));
    }
}
