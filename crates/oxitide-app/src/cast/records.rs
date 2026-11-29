//! What `cast.json` holds while the app runs (TC-D10, TC-D11): the running cast's record
//! and the cloud queues left to delete, kept in one place so every write sees both.
//!
//! - A cast that reaches its device writes its record ([`Records::start`]) and keeps it
//!   current from the adapter's snapshot ([`Records::update`]).
//! - A queue the adapter could not delete ([`Records::add_leftover`]) joins the list; the
//!   next start deletes it.
//! - A clean stop clears the record ([`Records::finish`]); *Leave it playing* keeps it for
//!   the next start's reattach.
//!
//! The file is the record with the leftovers as its `queues_to_delete`; with no record but
//! leftovers it is a record with an empty `device_id` (nothing to reattach, only queues to
//! delete); with neither it is removed. Every change writes at once, under one lock, so two
//! casts' writes never interleave. The writes are small (`<name>.tmp` and a rename): call
//! them off the main thread's async workers (`spawn_blocking`) where it matters.

use std::sync::{Arc, Mutex};

use super::store::{CastRecord, CastStore, QueueToDelete};

#[derive(Default)]
struct State {
    /// The cast the record belongs to (a generation) and the record. Generation 0 is a
    /// record read at startup.
    current: Option<(u64, CastRecord)>,
    leftovers: Vec<QueueToDelete>,
}

pub struct Records {
    store: Arc<CastStore>,
    state: Mutex<State>,
}

impl Records {
    pub fn new(store: Arc<CastStore>) -> Self {
        Self {
            store,
            state: Mutex::new(State::default()),
        }
    }

    pub fn store(&self) -> &CastStore {
        &self.store
    }

    /// Startup: the file's record (with a device and a queue) and its leftovers become
    /// the state. `None` when the file does not read (it is removed then).
    pub fn load(&self) -> Option<CastRecord> {
        let Some(record) = self.store.read() else {
            let _ = self.store.remove();
            return None;
        };
        let mut state = self.state.lock().unwrap();
        state.leftovers = record.queues_to_delete.clone();
        state.current = has_cast(&record).then(|| {
            (
                0,
                CastRecord {
                    queues_to_delete: Vec::new(),
                    ..record.clone()
                },
            )
        });
        Some(record)
    }

    /// The leftovers now.
    pub fn leftovers(&self) -> Vec<QueueToDelete> {
        self.state.lock().unwrap().leftovers.clone()
    }

    /// The record of cast `gen`, if it is the current one.
    #[cfg(test)]
    pub fn current(&self, gen: u64) -> Option<CastRecord> {
        let state = self.state.lock().unwrap();
        state
            .current
            .as_ref()
            .filter(|(at, _)| *at == gen)
            .map(|(_, record)| record.clone())
    }

    /// Cast `gen` reached its device with `record`. A record of another cast (one left
    /// playing) whose queue is not this one's goes to the leftovers: its device has a new
    /// session now.
    pub fn start(&self, gen: u64, record: CastRecord) {
        let mut state = self.state.lock().unwrap();
        if let Some((_, old)) = state.current.take() {
            if let Some(queue) = old
                .queue_id
                .filter(|id| Some(id) != record.queue_id.as_ref())
            {
                push_unique(
                    &mut state.leftovers,
                    QueueToDelete {
                        id: queue,
                        etag: old.etag,
                    },
                );
            }
        }
        state.current = Some((gen, record));
        self.persist(&state);
    }

    /// Cast `gen`'s record moved (the adapter's snapshot); stale generations change
    /// nothing.
    pub fn update(&self, gen: u64, f: impl FnOnce(&mut CastRecord)) {
        let mut state = self.state.lock().unwrap();
        let Some((_, record)) = state.current.as_mut().filter(|(at, _)| *at == gen) else {
            return;
        };
        let before = record.clone();
        f(record);
        if *record != before {
            self.persist(&state);
        }
    }

    /// Rewrites cast `gen`'s record as it is (a fresh `written_at`: *Leave it playing*).
    pub fn touch(&self, gen: u64) {
        let state = self.state.lock().unwrap();
        if state.current.as_ref().is_some_and(|(at, _)| *at == gen) {
            self.persist(&state);
        }
    }

    pub fn add_leftover(&self, queue: QueueToDelete) {
        let mut state = self.state.lock().unwrap();
        if push_unique(&mut state.leftovers, queue) {
            self.persist(&state);
        }
    }

    /// Leftovers that were deleted (or are gone) leave the list.
    pub fn deleted(&self, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        let mut state = self.state.lock().unwrap();
        state.leftovers.retain(|queue| !ids.contains(&queue.id));
        self.persist(&state);
    }

    /// Cast `gen` ended. `keep` (*Leave it playing*) keeps its record for the next
    /// start; otherwise it goes, and `queue_left` (its queue, when the stop could not
    /// confirm the `DELETE`) joins the leftovers.
    pub fn finish(&self, gen: u64, keep: bool, queue_left: bool) {
        let mut state = self.state.lock().unwrap();
        if !state.current.as_ref().is_some_and(|(at, _)| *at == gen) {
            return;
        }
        if keep {
            self.persist(&state);
            return;
        }
        if let Some((_, record)) = state.current.take() {
            if queue_left {
                if let Some(id) = record.queue_id {
                    push_unique(
                        &mut state.leftovers,
                        QueueToDelete {
                            id,
                            etag: record.etag,
                        },
                    );
                }
            }
        }
        self.persist(&state);
    }

    /// The startup record is done with (reattached elsewhere, gone or stopped): it goes,
    /// with its queue as a leftover when `queue_left`.
    pub fn drop_startup(&self, queue_left: bool) {
        self.finish(0, false, queue_left);
    }

    fn persist(&self, state: &State) {
        let leftovers = state.leftovers.clone();
        let result = match &state.current {
            Some((_, record)) => self.store.write(&CastRecord {
                queues_to_delete: leftovers,
                ..record.clone()
            }),
            None if !leftovers.is_empty() => self.store.write(&leftovers_only(leftovers)),
            None => self.store.remove(),
        };
        if let Err(e) = result {
            tracing::warn!("connect: cast.json not updated: {e}");
        }
    }
}

/// Whether a record names a cast to reattach to (a leftovers-only file does not).
pub fn has_cast(record: &CastRecord) -> bool {
    !record.device_id.is_empty() && record.queue_id.is_some()
}

fn leftovers_only(queues: Vec<QueueToDelete>) -> CastRecord {
    CastRecord {
        device_id: String::new(),
        device_name: String::new(),
        session_id: String::new(),
        queue_id: None,
        etag: None,
        queue_rev: 0,
        queues_to_delete: queues,
        written_at: 0,
    }
}

fn push_unique(list: &mut Vec<QueueToDelete>, queue: QueueToDelete) -> bool {
    if let Some(existing) = list.iter_mut().find(|q| q.id == queue.id) {
        if queue.etag.is_some() && existing.etag != queue.etag {
            existing.etag = queue.etag;
            return true;
        }
        return false;
    }
    list.push(queue);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cast::tests::temp_dir;

    fn record(queue: &str) -> CastRecord {
        CastRecord {
            device_id: "fake-device-0001".into(),
            device_name: "Living room".into(),
            session_id: "s".into(),
            queue_id: Some(queue.into()),
            etag: Some("\"e1\"".into()),
            queue_rev: 3,
            queues_to_delete: Vec::new(),
            written_at: 0,
        }
    }

    fn records(name: &str) -> (std::path::PathBuf, Records) {
        let dir = temp_dir(name);
        let store = Arc::new(CastStore::with_path(Some(dir.join("cast.json"))));
        (dir, Records::new(store))
    }

    #[test]
    fn a_clean_stop_removes_the_file_and_leave_keeps_it() {
        let (dir, records) = records("records-stop");
        records.start(1, record("q1"));
        assert_eq!(
            records.store().read().unwrap().queue_id.as_deref(),
            Some("q1")
        );
        records.update(1, |r| r.queue_rev = 9);
        assert_eq!(records.store().read().unwrap().queue_rev, 9);
        records.update(7, |r| r.queue_rev = 100);
        assert_eq!(records.store().read().unwrap().queue_rev, 9, "a stale cast");
        records.finish(1, false, false);
        assert!(!records.store().exists(), "removed on a clean stop");

        records.start(2, record("q2"));
        records.finish(2, true, false);
        assert_eq!(
            records.store().read().unwrap().queue_id.as_deref(),
            Some("q2"),
            "left playing: kept"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn leftovers_survive_a_clean_stop_and_a_new_cast_takes_over_a_left_one() {
        let (dir, records) = records("records-left");
        records.start(1, record("q1"));
        records.add_leftover(QueueToDelete {
            id: "old".into(),
            etag: None,
        });
        records.add_leftover(QueueToDelete {
            id: "old".into(),
            etag: None,
        });
        records.finish(1, false, true);
        let file = records.store().read().unwrap();
        assert!(!has_cast(&file), "leftovers only");
        let ids: Vec<_> = file
            .queues_to_delete
            .iter()
            .map(|q| q.id.as_str())
            .collect();
        assert_eq!(ids, ["old", "q1"], "the unconfirmed queue joined");

        records.deleted(&["old".into(), "q1".into()]);
        assert!(!records.store().exists());

        // A cast left playing, then a new cast: the old queue is a leftover.
        records.start(2, record("q2"));
        records.finish(2, true, false);
        records.start(3, record("q3"));
        let file = records.store().read().unwrap();
        assert_eq!(file.queue_id.as_deref(), Some("q3"));
        assert_eq!(file.queues_to_delete.len(), 1);
        assert_eq!(file.queues_to_delete[0].id, "q2");
        assert_eq!(file.queues_to_delete[0].etag.as_deref(), Some("\"e1\""));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn startup_loads_the_record_and_its_leftovers() {
        let (dir, records) = records("records-load");
        let mut saved = record("q1");
        saved.queues_to_delete = vec![QueueToDelete {
            id: "old".into(),
            etag: None,
        }];
        records.store().write(&saved).unwrap();
        let loaded = records.load().unwrap();
        assert!(has_cast(&loaded));
        assert_eq!(records.leftovers().len(), 1);
        assert_eq!(records.current(0).unwrap().queue_id.as_deref(), Some("q1"));
        // Reattached: the same queue is no leftover.
        records.start(5, record("q1"));
        assert_eq!(records.leftovers().len(), 1);

        std::fs::write(records.store().path_for_tests(), "{ nope").unwrap();
        assert!(records.load().is_none());
        assert!(!records.store().exists(), "a damaged file is removed");
        let _ = std::fs::remove_dir_all(dir);
    }
}
