//! A running cast, kept for the next start (TC-D10, TC-D11): `config\cast.json`.
//!
//! Written when a cast starts (and as its mirror moves), removed when it ends cleanly. A
//! file left by *Leave it playing* or a crash is what the next start's reattach reads;
//! startup reads it only when it exists (spec §7). `records.rs` is its one writer.
//!
//! The file: `{ "version": 1, "device_id", "device_name", "session_id", "queue_id",
//! "etag", "queue_rev", "queues_to_delete": [{ "id", "etag" }], "written_at" }`
//! (`written_at` in Unix seconds, set by [`CastStore::write`]). Written through
//! `<name>.tmp` and a rename. An empty `device_id` is a file with only queues to delete.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

const FILE_VERSION: u32 = 1;

/// A cloud queue left to delete (TC-D10: an exit that could not delete it in its
/// budget). Its last ETag, when known, is what the `DELETE`'s `If-Match` needs; without
/// one the adapter reads the queue first.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueToDelete {
    pub id: String,
    #[serde(default)]
    pub etag: Option<String>,
}

impl std::fmt::Debug for QueueToDelete {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QueueToDelete")
            .field("etag", &self.etag.as_ref().map(|_| "<redacted>"))
            .finish_non_exhaustive()
    }
}

/// What `cast.json` holds. Its `Debug` shows only the device name, the revision and how
/// many queues are left to delete: the ids are never logged (spec §5.7).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CastRecord {
    /// The device's TXT `id`.
    pub device_id: String,
    pub device_name: String,
    pub session_id: String,
    /// The cloud queue the device plays, once created.
    #[serde(default)]
    pub queue_id: Option<String>,
    /// That queue's last ETag.
    #[serde(default)]
    pub etag: Option<String>,
    /// The engine `queue_rev` the cloud queue mirrors.
    #[serde(default)]
    pub queue_rev: u64,
    #[serde(default)]
    pub queues_to_delete: Vec<QueueToDelete>,
    /// When the file was last written (Unix seconds), for the reattach's "time since the
    /// quit". Set by [`CastStore::write`].
    #[serde(default)]
    pub written_at: i64,
}

impl std::fmt::Debug for CastRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CastRecord")
            .field("device_name", &self.device_name)
            .field("has_queue", &self.queue_id.is_some())
            .field("queue_rev", &self.queue_rev)
            .field("queues_to_delete", &self.queues_to_delete.len())
            .field("written_at", &self.written_at)
            .finish_non_exhaustive()
    }
}

#[derive(Serialize, Deserialize)]
struct CastFile {
    version: u32,
    #[serde(flatten)]
    record: CastRecord,
}

pub struct CastStore {
    path: Option<PathBuf>,
}

impl CastStore {
    pub fn with_path(path: Option<PathBuf>) -> Self {
        Self { path }
    }

    /// Whether a file is there (spec §7: the startup reattach looks only when it is).
    pub fn exists(&self) -> bool {
        self.path.as_ref().is_some_and(|path| path.is_file())
    }

    #[cfg(test)]
    pub fn path_for_tests(&self) -> &std::path::Path {
        self.path.as_deref().expect("a test store has a path")
    }

    /// The record, or `None` when there is no file or it does not read (logged without
    /// its content).
    pub fn read(&self) -> Option<CastRecord> {
        let path = self.path.as_ref()?;
        if !path.is_file() {
            return None;
        }
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) => {
                tracing::warn!("connect: cast.json could not be read: {e}");
                return None;
            }
        };
        match serde_json::from_str::<CastFile>(&text) {
            Ok(file) if file.version == FILE_VERSION => Some(file.record),
            Ok(_) => {
                tracing::warn!("connect: cast.json has an unknown version");
                None
            }
            Err(_) => {
                tracing::warn!("connect: cast.json does not read");
                None
            }
        }
    }

    /// Writes `record`, stamping `written_at` with now.
    pub fn write(&self, record: &CastRecord) -> Result<(), String> {
        self.write_at(record, super::now_unix())
    }

    pub fn write_at(&self, record: &CastRecord, at: i64) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Err("no config directory available".to_string());
        };
        let mut record = record.clone();
        record.written_at = at;
        let text = serde_json::to_string_pretty(&CastFile {
            version: FILE_VERSION,
            record,
        })
        .map_err(|e| e.to_string())?;
        super::write_atomic(path, &text).map_err(|e| {
            tracing::warn!("connect: could not save cast.json: {e}");
            format!("could not save the cast: {e}")
        })
    }

    /// Removes the file (a cast that ended cleanly). A missing file is fine.
    pub fn remove(&self) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => {
                tracing::warn!("connect: could not remove cast.json: {e}");
                Err(format!("could not remove the cast: {e}"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cast::tests::temp_dir;

    const SESSION: &str = "11111111-2222-3333-4444-555555555555";
    const QUEUE: &str = "66666666-7777-8888-9999-000000000000";

    fn record() -> CastRecord {
        CastRecord {
            device_id: "fake-device-0001".into(),
            device_name: "Living room".into(),
            session_id: SESSION.into(),
            queue_id: Some(QUEUE.into()),
            etag: Some("\"etag-1\"".into()),
            queue_rev: 42,
            queues_to_delete: vec![QueueToDelete {
                id: "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee".into(),
                etag: Some("\"etag-0\"".into()),
            }],
            written_at: 0,
        }
    }

    #[test]
    fn write_read_and_remove() {
        let dir = temp_dir("store");
        let path = dir.join("cast.json");
        let store = CastStore::with_path(Some(path.clone()));
        assert!(!store.exists());
        assert_eq!(store.read(), None);
        store.remove().unwrap();

        store.write_at(&record(), 1_764_000_000).unwrap();
        assert!(store.exists());
        assert!(!dir.join("cast.json.tmp").exists());
        let read = store.read().unwrap();
        assert_eq!(
            read,
            CastRecord {
                written_at: 1_764_000_000,
                ..record()
            }
        );
        let value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["version"], 1);
        assert_eq!(value["queue_rev"], 42);
        assert_eq!(value["queues_to_delete"][0]["etag"], "\"etag-0\"");

        store.remove().unwrap();
        assert!(!store.exists());
        assert_eq!(store.read(), None);

        store.write(&record()).unwrap();
        assert!(
            store.read().unwrap().written_at > 1_700_000_000,
            "stamped with now"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_damaged_or_newer_file_reads_as_none() {
        let dir = temp_dir("store-bad");
        let path = dir.join("cast.json");
        let store = CastStore::with_path(Some(path.clone()));
        std::fs::write(&path, "{ nope").unwrap();
        assert_eq!(store.read(), None);
        std::fs::write(
            &path,
            serde_json::json!({"version": 2, "device_id": "a", "device_name": "A", "session_id": "s"})
                .to_string(),
        )
        .unwrap();
        assert_eq!(store.read(), None);
        // A minimal version-1 file (no queue yet) reads with defaults.
        std::fs::write(
            &path,
            serde_json::json!({"version": 1, "device_id": "a", "device_name": "A", "session_id": "s"})
                .to_string(),
        )
        .unwrap();
        let read = store.read().unwrap();
        assert_eq!(read.queue_id, None);
        assert!(read.queues_to_delete.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn debug_hides_the_ids() {
        let shown = format!("{:?}", record());
        for secret in [
            "fake-device-0001",
            SESSION,
            QUEUE,
            "aaaaaaaa",
            "etag-1",
            "etag-0",
        ] {
            assert!(!shown.contains(secret), "{secret} in {shown}");
        }
        assert!(shown.contains("Living room"), "{shown}");
        assert!(shown.contains("42"), "{shown}");
    }
}
