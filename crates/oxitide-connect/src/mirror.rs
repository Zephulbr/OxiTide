//! The queue mirror (spec §5.3, TC-D1, TC-D4): one writer task that owns the
//! cloud queue, its ETag and the map between cloud item ids and the engine's
//! `(index, rev)`.
//!
//! The engine's revisions arrive in order and are coalesced: the newest is
//! applied after [`MirrorTiming::coalesce`] of quiet (at most
//! [`MirrorTiming::coalesce_max`] after the first). Each one is diffed
//! ([`crate::diff`]) against the copy and written as `PUT` / `PATCH` /
//! `DELETE items`, each chained on the ETag; the controller then sends one
//! `refreshQueue`. More than [`MAX_OPS`] operations, a `412` or a queue that is
//! gone re-creates the queue instead, and the controller re-loads the device
//! at the current item (spec: audible, so for rare cases only).
//!
//! **A new list** is re-created too, however few its edits (T67c): a
//! revision that removes the item the device plays, or whose current item
//! the cloud queue does not hold yet (a new play: the engine sends the
//! revision, then a select of its current item). Contiguous inserts are
//! paged, so 4 items → 291 was 7 operations; written as edits, the bench
//! receiver refused the `refreshQueue` that took its item away (`1003`) and
//! then refused everything (2026-12-01). Edits that keep the device's item
//! (*play next*, *add*, removing or moving another row, shuffle) stay edits.
//!
//! **Window.** Only TIDAL items go to the cloud (Local ones are skipped,
//! TC-D4), at most [`WINDOW_CAP`] of them around the device's item
//! ([`WINDOW_BEFORE`] before it); a new queue starts with one page of
//! [`PAGE`] around that item so the device can start, and the rest follows as
//! ordinary inserts. The window slides when the focus (the device's item, or
//! a selected one) comes within [`WINDOW_MARGIN`] of an edge that is not the
//! queue's own.
//!
//! **The map** is by key: every cloud entry whose key the engine's revision
//! has gets that revision's `RenderItem` as soon as the revision is planned;
//! entries about to be removed keep their older one (the engine resolves an
//! older revision by track). Logs carry no queue or item ids (spec §5.7).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use oxitide_audio::queue::QueueItem;
use oxitide_audio::render::{RenderItem, RenderQueue};
use oxitide_tidal::connect_queue::{
    CloudQueueItem, ConnectQueues, ETag, InsertMode, NewItemProperties, NewQueueItem, RepeatMode,
};
use tokio::sync::mpsc;
use tokio::time::{sleep_until, Instant};

use crate::controller::DeviceState;
use crate::diff::{self, DiffOp, Key, Place, PAGE};
use crate::messages::{MediaInfo, MediaType, Metadata};

/// The most TIDAL items the cloud queue holds (spec §5.3).
pub(crate) const WINDOW_CAP: usize = 1_000;
/// How many of them come before the device's item when the window moves.
pub(crate) const WINDOW_BEFORE: usize = 100;
/// The window moves when the focus is this close to one of its inner edges.
pub(crate) const WINDOW_MARGIN: usize = 100;
/// A diff longer than this re-creates the queue (spec §5.3).
pub(crate) const MAX_OPS: usize = 50;
/// How many items before the device's item a new queue's first page holds.
const FIRST_PAGE_BEFORE: usize = 10;
/// Failed edits are retried this many times (after a re-read) before the
/// mirror waits for the next revision.
const EDIT_ATTEMPTS: u32 = 3;
const RETRY_AFTER: Duration = Duration::from_secs(2);

#[derive(Debug, Clone)]
pub(crate) struct MirrorTiming {
    pub coalesce: Duration,
    pub coalesce_max: Duration,
}

/// One cloud queue item, as the mirror knows it.
#[derive(Clone)]
pub(crate) struct Entry {
    /// The cloud item id (what the device reports).
    pub id: String,
    pub key: Key,
    /// Where the engine has it, as of the newest revision that has its key.
    pub engine: Option<RenderItem>,
    /// What `selectQueueItem` and `loadCloudQueue` show for it.
    pub metadata: Metadata,
}

impl Entry {
    pub(crate) fn media(&self) -> MediaInfo {
        MediaInfo {
            item_id: self.id.clone(),
            media_id: self.key.0.to_string(),
            media_type: MediaType::Track,
            metadata: self.metadata.clone(),
        }
    }
}

/// The mirror's state, shared with the controller (which reads the map and
/// sets the repeat mode a new queue gets). Locked briefly, never across an
/// await.
#[derive(Default)]
pub(crate) struct View {
    pub queue_id: Option<String>,
    pub etag: Option<ETag>,
    pub entries: Vec<Entry>,
    /// The engine revision the map is for.
    pub rev: Option<u64>,
    /// Whether the last entry is the engine's last TIDAL item (the window
    /// reaches the queue's end): only then can the device end the queue.
    pub reaches_end: bool,
    pub repeat: RepeatMode,
}

impl View {
    pub(crate) fn by_id(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub(crate) fn is_last(&self, id: &str) -> bool {
        self.reaches_end && self.entries.last().is_some_and(|e| e.id == id)
    }

    /// The entry for an engine item, once the mirror has planned its
    /// revision. Exact at that revision; after a newer one, the same track
    /// nearest the index. `None` while the revision is still ahead.
    pub(crate) fn for_engine(&self, item: &RenderItem) -> Option<&Entry> {
        let rev = self.rev?;
        if rev < item.rev {
            return None;
        }
        let exact = self
            .entries
            .iter()
            .find(|e| e.engine.as_ref() == Some(item));
        if exact.is_some() || rev == item.rev {
            return exact;
        }
        self.entries
            .iter()
            .filter(|e| {
                e.engine
                    .as_ref()
                    .is_some_and(|en| en.track_id == item.track_id)
            })
            .min_by_key(|e| {
                e.engine
                    .as_ref()
                    .map_or(usize::MAX, |en| en.index.abs_diff(item.index))
            })
    }

    /// The queue to delete at the end of the cast.
    pub(crate) fn queue(&self) -> Option<(String, Option<ETag>)> {
        self.queue_id.clone().map(|id| (id, self.etag.clone()))
    }
}

pub(crate) enum MirrorCommand {
    /// A fresh cast: create the queue around `start` (an engine index).
    Load {
        queue: RenderQueue,
        start: usize,
    },
    /// A reattach: the view holds the cloud queue as read; map it onto
    /// `queue`, the device being on `device_item` (a cloud id).
    Adopt {
        queue: RenderQueue,
        device_item: Option<String>,
    },
    Revision(RenderQueue),
    /// The device is on, or was told to play, this engine item: the window
    /// follows it.
    Focus(RenderItem),
    /// The device named an item the copy does not have: re-read the queue.
    Resync,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failure {
    LoadFailed,
    ConnectChanged,
    SignedOut,
}

// A few of these per cast: the size difference does not matter.
#[allow(clippy::large_enum_variant)]
pub(crate) enum MirrorEvent {
    /// A queue was created; the device must load it at `current`. `retired`
    /// is the queue it replaces, to delete once the device has the new one.
    Created {
        queue_id: String,
        current: MediaInfo,
        item: RenderItem,
        retired: Option<(String, Option<ETag>)>,
    },
    /// A reattach's map is built (no write has been sent yet).
    Adopted,
    /// A revision is written (`changed`: something was sent, so the device
    /// should re-read the queue).
    Applied {
        changed: bool,
    },
    /// The copy was re-read after the device named an unknown item.
    Resynced,
    Failed(Failure),
}

/// One TIDAL item of the engine's queue, as the cloud should hold it.
struct Target {
    key: Key,
    engine: RenderItem,
    new: NewQueueItem,
    metadata: Metadata,
}

pub(crate) fn metadata(item: &QueueItem) -> Metadata {
    Metadata {
        title: item.title.clone(),
        artists: if item.artist.is_empty() {
            Vec::new()
        } else {
            vec![item.artist.clone()]
        },
        album_title: (!item.album.is_empty()).then(|| item.album.clone()),
        duration_ms: (item.duration_secs > 0).then(|| u64::from(item.duration_secs) * 1000),
        images: None,
    }
}

/// Every TIDAL item of `queue`, keyed, in play order.
fn targets(queue: &RenderQueue) -> Vec<Target> {
    let castable: Vec<(usize, &QueueItem, u64)> = queue
        .castable()
        .filter_map(|(index, item)| item.track_id.tidal_id().map(|id| (index, item, id)))
        .collect();
    let keys = diff::keys(castable.iter().map(|(_, _, id)| *id));
    castable
        .into_iter()
        .zip(keys)
        .enumerate()
        .map(|(position, ((index, item, id), key))| Target {
            key,
            engine: RenderItem {
                index,
                rev: queue.rev,
                track_id: item.track_id.clone(),
            },
            new: NewQueueItem::track(
                id.to_string(),
                NewItemProperties {
                    active: false,
                    original_order: item.ordinal.unwrap_or(position as u32),
                    source_id: item
                        .album_id
                        .as_ref()
                        .and_then(|a| a.tidal_id())
                        .map(|a| a.to_string())
                        .unwrap_or_default(),
                    source_type: "ALBUM".into(),
                },
            ),
            metadata: metadata(item),
        })
        .collect()
}

/// The window `[start, end)` over `len` TIDAL items around `focus`.
pub(crate) fn window(len: usize, focus: usize, previous: Option<(usize, usize)>) -> (usize, usize) {
    if len <= WINDOW_CAP {
        return (0, len);
    }
    let focus = focus.min(len - 1);
    if let Some((start, end)) = previous {
        let end = end.min(len);
        let inside = focus >= start && focus < end && end - start == WINDOW_CAP;
        let near_start = start > 0 && focus < start + WINDOW_MARGIN;
        let near_end = end < len && focus + WINDOW_MARGIN >= end;
        if inside && !near_start && !near_end {
            return (start, end);
        }
    }
    let start = focus.saturating_sub(WINDOW_BEFORE).min(len - WINDOW_CAP);
    (start, start + WINDOW_CAP)
}

/// The engine index `item` names in `queue`: exact at its revision, else
/// the same track nearest its old index (the engine's own rule).
fn resolve(queue: &RenderQueue, item: &RenderItem) -> Option<usize> {
    if item.rev == queue.rev
        && queue
            .items
            .get(item.index)
            .is_some_and(|i| i.track_id == item.track_id)
    {
        return Some(item.index);
    }
    queue
        .items
        .iter()
        .enumerate()
        .filter(|(_, i)| i.track_id == item.track_id)
        .min_by_key(|(index, _)| index.abs_diff(item.index))
        .map(|(index, _)| index)
}

/// Why a revision is a new list for the device rather than edits to its
/// queue: `None` when the device's item stays and the revision's current
/// item (`current`, given only for a revision not planned before) is
/// already in the cloud queue.
fn new_list(
    cloud: &[Key],
    wanted: &HashMap<Key, &Target>,
    device: Option<Key>,
    current: Option<Key>,
) -> Option<&'static str> {
    if device.is_some_and(|key| !wanted.contains_key(&key)) {
        return Some("the device's item is removed");
    }
    if current.is_some_and(|key| !cloud.contains(&key)) {
        return Some("the current item is new");
    }
    None
}

/// How an edit failed.
enum Trouble {
    /// Stale ETag, or the queue is gone: re-create.
    Recreate,
    Fatal(Failure),
    /// Network or server trouble: re-read and try again later.
    Retry,
}

fn trouble(e: &oxitide_tidal::Error) -> Trouble {
    use oxitide_tidal::Error as E;
    match e {
        E::QueueStale | E::NotFound(_) => Trouble::Recreate,
        E::ConnectChanged { .. } => Trouble::Fatal(Failure::ConnectChanged),
        E::Unauthorized => Trouble::Fatal(Failure::SignedOut),
        _ => Trouble::Retry,
    }
}

fn create_failure(e: &oxitide_tidal::Error) -> Failure {
    match trouble(e) {
        Trouble::Fatal(f) => f,
        _ => Failure::LoadFailed,
    }
}

/// A short, fixed description of a queue error for logs (no id, no body).
pub(crate) fn describe(e: &oxitide_tidal::Error) -> String {
    use oxitide_tidal::Error as E;
    match e {
        E::Api { status, .. } => format!("HTTP {status}"),
        E::QueueStale => "stale ETag (412)".into(),
        E::ConnectChanged { status } => format!("connect changed (HTTP {status})"),
        E::NotFound(_) => "not found".into(),
        E::Unauthorized => "unauthorized".into(),
        E::Http(_) | E::Io(_) | E::Tls(_) => "network error".into(),
        E::RateLimited => "rate limited".into(),
        E::Json(_) => "unexpected answer".into(),
        _ => "error".into(),
    }
}

/// Every item of a cloud queue, in pages of [`PAGE`], with its current ETag.
pub(crate) async fn read_queue(
    queues: &ConnectQueues,
    id: &str,
) -> oxitide_tidal::Result<(Vec<CloudQueueItem>, ETag)> {
    let (_, etag) = queues.get(id).await?;
    let mut all = Vec::new();
    let mut offset = 0u64;
    loop {
        let page = queues.items(id, offset, PAGE as u32).await?;
        let received = page.items.len();
        all.extend(page.items);
        offset += PAGE as u64;
        let done = match page.total {
            Some(total) => offset >= total,
            None => received < PAGE,
        };
        if received == 0 || done {
            return Ok((all, etag));
        }
    }
}

/// Cloud items as entries with keys by their order (a queue read back, not
/// written by this mirror). Items that are not tracks with numeric ids are
/// dropped.
pub(crate) fn entries_from_cloud(items: &[CloudQueueItem]) -> Vec<Entry> {
    let usable: Vec<(&CloudQueueItem, u64)> = items
        .iter()
        .filter_map(|i| i.media_id.parse::<u64>().ok().map(|m| (i, m)))
        .collect();
    let keys = diff::keys(usable.iter().map(|(_, m)| *m));
    usable
        .into_iter()
        .zip(keys)
        .map(|((item, _), key)| Entry {
            id: item.id.clone(),
            key,
            engine: None,
            metadata: Metadata::default(),
        })
        .collect()
}

/// `DELETE` a queue; a stale ETag is read again once. `Ok` when it is gone.
pub(crate) async fn delete_queue(
    queues: &ConnectQueues,
    id: &str,
    etag: Option<&ETag>,
) -> oxitide_tidal::Result<()> {
    let etag = match etag {
        Some(etag) => etag.clone(),
        None => queues.get(id).await?.1,
    };
    match queues.delete(id, &etag).await {
        Ok(()) | Err(oxitide_tidal::Error::NotFound(_)) => Ok(()),
        Err(oxitide_tidal::Error::QueueStale) => {
            let (_, fresh) = queues.get(id).await?;
            queues.delete(id, &fresh).await
        }
        Err(e) => Err(e),
    }
}

pub(crate) struct Mirror {
    queues: ConnectQueues,
    view: Arc<Mutex<View>>,
    /// Where the controller last saw the device (its cloud item). Read
    /// alone, never with the view locked.
    device: Arc<Mutex<DeviceState>>,
    events: mpsc::UnboundedSender<MirrorEvent>,
    commands: mpsc::UnboundedReceiver<MirrorCommand>,
    timing: MirrorTiming,
    latest: Option<RenderQueue>,
    focus: Option<RenderItem>,
    window: Option<(usize, usize)>,
    /// When the next plan runs: the coalesced revision's time, and the
    /// first revision it waits for.
    due: Option<Instant>,
    first_pending: Option<Instant>,
    /// A plan is wanted now (a load, a window move, a re-read).
    urgent: bool,
    failures: u32,
    /// A queue to create before anything else (a fresh cast).
    must_create: bool,
    /// The next plan announces `Adopted` once its map is built.
    adopting: bool,
    /// A fatal failure: nothing more is written.
    dead: bool,
}

impl Mirror {
    pub(crate) fn new(
        queues: ConnectQueues,
        view: Arc<Mutex<View>>,
        device: Arc<Mutex<DeviceState>>,
        events: mpsc::UnboundedSender<MirrorEvent>,
        commands: mpsc::UnboundedReceiver<MirrorCommand>,
        timing: MirrorTiming,
    ) -> Self {
        Self {
            queues,
            view,
            device,
            events,
            commands,
            timing,
            latest: None,
            focus: None,
            window: None,
            due: None,
            first_pending: None,
            urgent: false,
            failures: 0,
            must_create: false,
            adopting: false,
            dead: false,
        }
    }

    fn emit(&self, event: MirrorEvent) {
        let _ = self.events.send(event);
    }

    fn wake_at(&self) -> Option<Instant> {
        if self.urgent {
            Some(Instant::now())
        } else {
            self.due
        }
    }

    fn soon(&mut self) {
        self.urgent = true;
    }

    pub(crate) async fn run(mut self) {
        loop {
            let wake = self.wake_at();
            tokio::select! {
                biased;
                command = self.commands.recv() => match command {
                    None => return,
                    Some(command) => self.on_command(command).await,
                },
                _ = sleep_until(wake.unwrap_or_else(Instant::now)), if wake.is_some() => {
                    self.due = None;
                    self.first_pending = None;
                    self.urgent = false;
                    if !self.dead {
                        self.plan().await;
                    }
                }
            }
        }
    }

    async fn on_command(&mut self, command: MirrorCommand) {
        if self.dead {
            return;
        }
        match command {
            MirrorCommand::Load { queue, start } => {
                self.focus = queue.item(start);
                self.latest = Some(queue);
                self.must_create = true;
                self.soon();
            }
            MirrorCommand::Adopt { queue, device_item } => {
                let view = self.view.lock().unwrap();
                let device_key = device_item
                    .as_deref()
                    .and_then(|id| view.by_id(id))
                    .map(|e| e.key);
                drop(view);
                let targets = targets(&queue);
                self.focus = device_key
                    .and_then(|key| targets.iter().find(|t| t.key == key))
                    .map(|t| t.engine.clone())
                    .or_else(|| queue.current.and_then(|i| queue.item(i)));
                self.latest = Some(queue);
                self.adopting = true;
                self.soon();
            }
            MirrorCommand::Revision(queue) => {
                if let Some(current) = queue.current.and_then(|i| queue.item(i)) {
                    self.focus = Some(current);
                }
                self.latest = Some(queue);
                // The newest revision after `coalesce` of quiet, but never
                // more than `coalesce_max` after the first one waiting.
                let now = Instant::now();
                let first = *self.first_pending.get_or_insert(now);
                self.due = Some((now + self.timing.coalesce).min(first + self.timing.coalesce_max));
            }
            MirrorCommand::Focus(item) => {
                self.focus = Some(item);
                if self.window_moves() {
                    self.soon();
                }
            }
            MirrorCommand::Resync => {
                self.resync().await;
                self.emit(MirrorEvent::Resynced);
                self.soon();
            }
        }
    }

    /// The focus as a position among `targets`.
    fn focus_position(&self, queue: &RenderQueue, targets: &[Target]) -> usize {
        let index = self
            .focus
            .as_ref()
            .and_then(|f| resolve(queue, f))
            .or(queue.current)
            .unwrap_or(0);
        targets
            .iter()
            .position(|t| t.engine.index >= index)
            .unwrap_or(targets.len().saturating_sub(1))
    }

    fn window_moves(&self) -> bool {
        let Some(queue) = &self.latest else {
            return false;
        };
        let targets = targets(queue);
        let focus = self.focus_position(queue, &targets);
        window(targets.len(), focus, self.window) != self.window.unwrap_or((0, targets.len()))
    }

    async fn plan(&mut self) {
        let Some(queue) = self.latest.clone() else {
            return;
        };
        let all = targets(&queue);
        if all.is_empty() {
            // Nothing the device can play (Clear, an all-Local list): the
            // engine pauses the device, and the cloud keeps what it had
            // until there is something to write.
            if std::mem::take(&mut self.adopting) {
                self.emit(MirrorEvent::Adopted);
            }
            self.emit(MirrorEvent::Applied { changed: false });
            return;
        }
        let focus = self.focus_position(&queue, &all);
        let (start, end) = window(all.len(), focus, self.window);
        self.window = Some((start, end));
        let reaches_end = end == all.len();
        let mut wanted: Vec<Target> = all;
        wanted.truncate(end);
        let wanted: Vec<Target> = wanted.into_iter().skip(start).collect();
        let focus = focus - start;

        if self.must_create {
            self.must_create = false;
            self.create(&wanted, focus, reaches_end, false).await;
            return;
        }

        let by_key: HashMap<Key, &Target> = wanted.iter().map(|t| (t.key, t)).collect();
        let device_item = self.device.lock().unwrap().cloud_item.clone();
        let (cloud, device_key, new_rev) = {
            let mut view = self.view.lock().unwrap();
            let new_rev = view.rev != Some(queue.rev);
            let device_key = device_item
                .as_deref()
                .and_then(|id| view.by_id(id))
                .map(|e| e.key);
            view.rev = Some(queue.rev);
            view.reaches_end = reaches_end;
            for entry in &mut view.entries {
                if let Some(t) = by_key.get(&entry.key) {
                    entry.engine = Some(t.engine.clone());
                    entry.metadata = t.metadata.clone();
                }
            }
            let cloud: Vec<Key> = view.entries.iter().map(|e| e.key).collect();
            (cloud, device_key, new_rev)
        };
        let adopting = std::mem::take(&mut self.adopting);
        if adopting {
            self.emit(MirrorEvent::Adopted);
        }
        let keys: Vec<Key> = wanted.iter().map(|t| t.key).collect();
        let ops = diff::diff(&cloud, &keys);
        if ops.is_empty() {
            self.failures = 0;
            self.emit(MirrorEvent::Applied { changed: false });
            return;
        }
        // The revision's own current item, for a revision not planned
        // before (a window move or a retry keeps the earlier decision).
        let current = queue
            .current
            .filter(|_| new_rev)
            .and_then(|index| wanted.iter().find(|t| t.engine.index == index))
            .map(|t| t.key);
        // A reattach keeps the device where it is (TC-D11): no re-load.
        let replaced = (!adopting)
            .then(|| new_list(&cloud, &by_key, device_key, current))
            .flatten();
        if let Some(reason) = replaced {
            tracing::info!(
                reason,
                operations = ops.len(),
                "connect: a new list, re-creating the queue"
            );
            self.create(&wanted, focus, reaches_end, true).await;
            return;
        }
        if ops.len() > MAX_OPS {
            tracing::info!(
                operations = ops.len(),
                "connect: queue diff too long, re-creating the queue"
            );
            self.create(&wanted, focus, reaches_end, true).await;
            return;
        }
        tracing::debug!(operations = ops.len(), "connect: writing queue edits");
        for op in &ops {
            let outcome = self.execute(op, &by_key).await;
            let error = match outcome {
                Ok(Step::Done) => continue,
                // The copy was re-read and differs from what the plan
                // expected: plan again from it.
                Ok(Step::Replan) => None,
                Err(e) => Some(e),
            };
            if let Some(e) = &error {
                tracing::info!(error = describe(e), "connect: queue edit failed");
            }
            match error.as_ref().map(trouble) {
                Some(Trouble::Recreate) => {
                    self.create(&wanted, focus, reaches_end, true).await;
                }
                Some(Trouble::Fatal(failure)) => {
                    self.dead = true;
                    self.emit(MirrorEvent::Failed(failure));
                }
                retry @ (Some(Trouble::Retry) | None) => {
                    if retry.is_some() {
                        self.resync().await;
                    }
                    self.failures += 1;
                    if self.failures < EDIT_ATTEMPTS {
                        if retry.is_some() {
                            self.due = Some(Instant::now() + RETRY_AFTER);
                        } else {
                            self.soon();
                        }
                    } else {
                        // Give up on this revision; the next one tries
                        // again. The controller sends what it held.
                        self.failures = 0;
                    }
                    self.emit(MirrorEvent::Applied { changed: true });
                }
            }
            return;
        }
        self.failures = 0;
        self.emit(MirrorEvent::Applied { changed: true });
    }

    /// A new queue from one page of `wanted` around `focus`; the rest of the
    /// window follows as inserts on the next plan.
    async fn create(
        &mut self,
        wanted: &[Target],
        focus: usize,
        reaches_end: bool,
        recreated: bool,
    ) {
        let first = focus
            .saturating_sub(FIRST_PAGE_BEFORE)
            .min(wanted.len().saturating_sub(PAGE));
        let page = &wanted[first..(first + PAGE).min(wanted.len())];
        let position = (focus - first) as u64;
        let items: Vec<NewQueueItem> = page.iter().map(|t| t.new.clone()).collect();
        let repeat = self.view.lock().unwrap().repeat;
        let created = self.queues.create(&items, position, repeat).await;
        let (queue, mut etag) = match created {
            Ok(created) => created,
            Err(e) => {
                tracing::warn!(
                    error = describe(&e),
                    recreated,
                    "connect: could not create the cloud queue"
                );
                self.dead = true;
                self.emit(MirrorEvent::Failed(create_failure(&e)));
                return;
            }
        };
        let mut ids: Vec<String> = queue.items.iter().map(|i| i.id.clone()).collect();
        if !same_tracks(&queue.items, page) {
            match read_queue(&self.queues, &queue.id).await {
                Ok((items, fresh)) if same_tracks(&items, page) => {
                    ids = items.into_iter().map(|i| i.id).collect();
                    etag = fresh;
                }
                _ => {
                    tracing::warn!("connect: the new cloud queue does not list its items");
                    self.dead = true;
                    self.emit(MirrorEvent::Failed(Failure::LoadFailed));
                    return;
                }
            }
        }
        let entries: Vec<Entry> = page
            .iter()
            .zip(ids)
            .map(|(t, id)| Entry {
                id,
                key: t.key,
                engine: Some(t.engine.clone()),
                metadata: t.metadata.clone(),
            })
            .collect();
        let current = entries[focus - first].clone();
        let old = {
            let mut view = self.view.lock().unwrap();
            let old = view.queue();
            view.queue_id = Some(queue.id.clone());
            view.etag = Some(etag);
            view.entries = entries;
            view.rev = Some(current.engine.as_ref().map_or(0, |e| e.rev));
            view.reaches_end = reaches_end && first + page.len() == wanted.len();
            old
        };
        tracing::info!(
            items = page.len(),
            recreated,
            "connect: cloud queue created"
        );
        self.emit(MirrorEvent::Created {
            queue_id: queue.id,
            current: current.media(),
            item: current.engine.clone().expect("set above"),
            retired: old,
        });
        if page.len() < wanted.len() {
            // The rest of the window, in pages (spec §5.3).
            self.soon();
        } else {
            self.emit(MirrorEvent::Applied { changed: false });
        }
    }

    /// Re-reads the cloud queue into the copy (keys by order). Engine items
    /// are re-assigned on the next plan.
    async fn resync(&mut self) {
        let Some(id) = self.view.lock().unwrap().queue_id.clone() else {
            return;
        };
        match read_queue(&self.queues, &id).await {
            Ok((items, etag)) => {
                let mut entries = entries_from_cloud(&items);
                let mut view = self.view.lock().unwrap();
                // Keep what is known about entries that are still there.
                for entry in &mut entries {
                    if let Some(old) = view.by_id(&entry.id) {
                        entry.engine = old.engine.clone();
                        entry.metadata = old.metadata.clone();
                    }
                }
                view.entries = entries;
                view.etag = Some(etag);
            }
            Err(e) => {
                tracing::info!(
                    error = describe(&e),
                    "connect: could not re-read the cloud queue"
                );
                if let Trouble::Fatal(failure) = trouble(&e) {
                    self.dead = true;
                    self.emit(MirrorEvent::Failed(failure));
                }
            }
        }
    }

    /// Sends one operation and applies it to the copy.
    async fn execute(
        &mut self,
        op: &DiffOp,
        targets: &HashMap<Key, &Target>,
    ) -> oxitide_tidal::Result<Step> {
        let (queue_id, etag) = {
            let view = self.view.lock().unwrap();
            match (view.queue_id.clone(), view.etag.clone()) {
                (Some(id), Some(etag)) => (id, etag),
                _ => return Err(oxitide_tidal::Error::QueueStale),
            }
        };
        let id_of = |key: &Key| -> oxitide_tidal::Result<String> {
            self.view
                .lock()
                .unwrap()
                .entries
                .iter()
                .find(|e| e.key == *key)
                .map(|e| e.id.clone())
                .ok_or(oxitide_tidal::Error::QueueStale)
        };
        match op {
            DiffOp::Move { keys, after } => {
                let ids: Vec<String> = keys.iter().map(&id_of).collect::<Result<_, _>>()?;
                let after_id = after.as_ref().map(id_of).transpose()?;
                let next = self
                    .queues
                    .move_items(&queue_id, &etag, after_id.as_deref(), &ids)
                    .await?;
                let mut view = self.view.lock().unwrap();
                let mut keys_list: Vec<Key> = view.entries.iter().map(|e| e.key).collect();
                diff::apply(&mut keys_list, op);
                reorder(&mut view.entries, &keys_list);
                view.etag = Some(next);
            }
            DiffOp::Insert { keys, place } => {
                let (anchor, mode) = match place {
                    Place::After(k) => (Some(id_of(k)?), InsertMode::Append),
                    Place::Before(k) => (Some(id_of(k)?), InsertMode::Prepend),
                    Place::End => (None, InsertMode::Append),
                };
                let new: Vec<&Target> = keys
                    .iter()
                    .filter_map(|k| targets.get(k).copied())
                    .collect();
                let items: Vec<NewQueueItem> = new.iter().map(|t| t.new.clone()).collect();
                let (listed, next) = self
                    .queues
                    .append(&queue_id, &etag, anchor.as_deref(), &items, mode)
                    .await?;
                let expected: Vec<Key> = {
                    let view = self.view.lock().unwrap();
                    let mut list: Vec<Key> = view.entries.iter().map(|e| e.key).collect();
                    diff::apply(&mut list, op);
                    list
                };
                let ids: Vec<String> = if listed.len() == new.len()
                    && listed
                        .iter()
                        .zip(&new)
                        .all(|(l, t)| l.media_id == t.new.media_id)
                {
                    listed.into_iter().map(|i| i.id).collect()
                } else {
                    // The answer did not list them: read the queue back.
                    let (items, fresh) = read_queue(&self.queues, &queue_id).await?;
                    let items: Vec<CloudQueueItem> = items
                        .into_iter()
                        .filter(|i| i.media_id.parse::<u64>().is_ok())
                        .collect();
                    let media: Vec<u64> = items
                        .iter()
                        .filter_map(|i| i.media_id.parse().ok())
                        .collect();
                    let mut view = self.view.lock().unwrap();
                    view.etag = Some(fresh);
                    if media.len() != expected.len()
                        || media.iter().zip(&expected).any(|(m, k)| *m != k.0)
                    {
                        let mut entries = entries_from_cloud(&items);
                        for entry in &mut entries {
                            if let Some(old) = view.by_id(&entry.id) {
                                entry.engine = old.engine.clone();
                                entry.metadata = old.metadata.clone();
                            }
                        }
                        view.entries = entries;
                        return Ok(Step::Replan);
                    }
                    let mut entries = Vec::with_capacity(expected.len());
                    for (key, item) in expected.iter().zip(items) {
                        let old = view.entries.iter().find(|e| e.key == *key).cloned();
                        let target = targets.get(key);
                        entries.push(Entry {
                            id: item.id,
                            key: *key,
                            engine: target
                                .map(|t| t.engine.clone())
                                .or_else(|| old.as_ref().and_then(|o| o.engine.clone())),
                            metadata: target
                                .map(|t| t.metadata.clone())
                                .or_else(|| old.map(|o| o.metadata))
                                .unwrap_or_default(),
                        });
                    }
                    view.entries = entries;
                    return Ok(Step::Done);
                };
                let mut view = self.view.lock().unwrap();
                let fresh: Vec<Entry> = new
                    .iter()
                    .zip(ids)
                    .map(|(t, id)| Entry {
                        id,
                        key: t.key,
                        engine: Some(t.engine.clone()),
                        metadata: t.metadata.clone(),
                    })
                    .collect();
                let at = match place {
                    Place::End => view.entries.len(),
                    Place::After(k) => view
                        .entries
                        .iter()
                        .position(|e| e.key == *k)
                        .map_or(view.entries.len(), |p| p + 1),
                    Place::Before(k) => view.entries.iter().position(|e| e.key == *k).unwrap_or(0),
                };
                view.entries.splice(at..at, fresh);
                view.etag = Some(next);
            }
            DiffOp::Remove { key } => {
                let uid = id_of(key)?;
                let next = self.queues.remove_item(&queue_id, &etag, &uid).await?;
                let mut view = self.view.lock().unwrap();
                view.entries.retain(|e| e.key != *key);
                view.etag = Some(next);
            }
        }
        Ok(Step::Done)
    }
}

/// How one operation went, when it did not fail.
enum Step {
    Done,
    /// The copy was re-read and is not what the plan expected.
    Replan,
}

/// Whether the cloud items are `page`'s tracks, in order.
fn same_tracks(items: &[CloudQueueItem], page: &[Target]) -> bool {
    items.len() == page.len()
        && items
            .iter()
            .zip(page)
            .all(|(i, t)| i.media_id == t.new.media_id)
}

/// Puts `entries` in the order of `keys` (the same set).
fn reorder(entries: &mut Vec<Entry>, keys: &[Key]) {
    let mut by_key: HashMap<Key, Entry> = entries.drain(..).map(|e| (e.key, e)).collect();
    entries.extend(keys.iter().filter_map(|k| by_key.remove(k)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_queue_is_one_window() {
        assert_eq!(window(10, 3, None), (0, 10));
        assert_eq!(window(1_000, 999, None), (0, 1_000));
    }

    #[test]
    fn a_long_queue_is_capped_around_the_focus() {
        assert_eq!(window(5_000, 0, None), (0, 1_000));
        assert_eq!(window(5_000, 2_000, None), (1_900, 2_900));
        assert_eq!(window(5_000, 4_990, None), (4_000, 5_000));
    }

    #[test]
    fn the_window_slides_only_near_an_inner_edge() {
        let w = window(5_000, 2_000, None);
        assert_eq!(window(5_000, 2_500, Some(w)), w, "well inside");
        assert_eq!(
            window(5_000, 2_850, Some(w)),
            (2_750, 3_750),
            "near the end"
        );
        assert_eq!(
            window(5_000, 1_950, Some(w)),
            (1_850, 2_850),
            "near the start"
        );
        let first = window(5_000, 0, None);
        assert_eq!(
            window(5_000, 10, Some(first)),
            first,
            "the queue's own start"
        );
    }
}
