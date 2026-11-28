//! Known devices (TC-D8, TC-D12): every device a cast **started from the desktop**
//! reached, at most [`MAX_KNOWN`], the oldest use dropped first. Settings lists them with
//! *Forget*; the phone may cast only to these (the adapter task checks it).
//!
//! `config\cast_devices.json`:
//! `{ "version": 1, "devices": [{ "id", "name", "last_used" }] }`, newest use first,
//! `last_used` in Unix seconds. Written through `<name>.tmp` and a rename. A file that does
//! not read is taken as empty and left as it is until the next record or forget.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use super::KnownCastDeviceDto;

/// The most devices kept.
pub const MAX_KNOWN: usize = 8;
/// The longest device id accepted (a TXT `id` is short; this only bounds bad input).
const ID_MAX_BYTES: usize = 256;
const FILE_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownDevice {
    pub id: String,
    pub name: String,
    pub last_used: i64,
}

#[derive(Serialize, Deserialize)]
struct KnownFile {
    version: u32,
    #[serde(default)]
    devices: Vec<KnownDevice>,
}

pub struct KnownDevices {
    path: Option<PathBuf>,
    /// Loaded on first use, newest use first.
    devices: Mutex<Option<Vec<KnownDevice>>>,
}

impl KnownDevices {
    pub fn with_path(path: Option<PathBuf>) -> Self {
        Self {
            path,
            devices: Mutex::new(None),
        }
    }

    /// The devices, newest use first.
    pub fn list(&self) -> Vec<KnownDevice> {
        let mut devices = self.devices.lock().unwrap();
        self.loaded(&mut devices).clone()
    }

    pub fn dtos(&self) -> Vec<KnownCastDeviceDto> {
        self.list()
            .into_iter()
            .map(|device| KnownCastDeviceDto {
                id: device.id,
                name: device.name,
                last_used: device.last_used,
            })
            .collect()
    }

    /// The phone's check (TC-D12, the adapter task's `remote_cast_to`).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn contains(&self, id: &str) -> bool {
        self.list().iter().any(|device| device.id == id)
    }

    /// A cast started from the desktop reached `id` (TC-D8): it becomes the newest use,
    /// with its current name. Only the adapter calls this, and only for a desktop cast.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn record(&self, id: &str, name: &str) -> Result<(), String> {
        self.record_at(id, name, super::now_unix())
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn record_at(&self, id: &str, name: &str, at: i64) -> Result<(), String> {
        if id.is_empty() || id.len() > ID_MAX_BYTES {
            return Err("not a device id".to_string());
        }
        let mut devices = self.devices.lock().unwrap();
        let mut next = self.loaded(&mut devices).clone();
        next.retain(|device| device.id != id);
        next.insert(
            0,
            KnownDevice {
                id: id.to_string(),
                name: super::clean_name(name),
                last_used: at,
            },
        );
        next.truncate(MAX_KNOWN);
        self.persist(&next)?;
        *devices = Some(next);
        Ok(())
    }

    /// Forgets `id`. Forgetting a device that is not known changes nothing.
    pub fn forget(&self, id: &str) -> Result<(), String> {
        let mut devices = self.devices.lock().unwrap();
        let current = self.loaded(&mut devices);
        if !current.iter().any(|device| device.id == id) {
            return Ok(());
        }
        let next: Vec<KnownDevice> = current
            .iter()
            .filter(|device| device.id != id)
            .cloned()
            .collect();
        self.persist(&next)?;
        *devices = Some(next);
        Ok(())
    }

    fn loaded<'a>(&self, slot: &'a mut Option<Vec<KnownDevice>>) -> &'a mut Vec<KnownDevice> {
        slot.get_or_insert_with(|| read(self.path.as_deref()))
    }

    fn persist(&self, devices: &[KnownDevice]) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let text = serde_json::to_string_pretty(&KnownFile {
            version: FILE_VERSION,
            devices: devices.to_vec(),
        })
        .map_err(|e| e.to_string())?;
        super::write_atomic(path, &text).map_err(|e| {
            tracing::warn!("connect: could not save the known devices: {e}");
            format!("could not save the known devices: {e}")
        })
    }
}

/// The file's devices, newest use first and at most [`MAX_KNOWN`]; empty when it is
/// missing or does not read.
fn read(path: Option<&std::path::Path>) -> Vec<KnownDevice> {
    let Some(text) = path.and_then(|path| std::fs::read_to_string(path).ok()) else {
        return Vec::new();
    };
    let mut devices = match serde_json::from_str::<KnownFile>(&text) {
        Ok(file) => file.devices,
        Err(_) => {
            tracing::warn!("connect: cast_devices.json does not read; known devices start empty");
            return Vec::new();
        }
    };
    devices.retain(|device| !device.id.is_empty() && device.id.len() <= ID_MAX_BYTES);
    // Stable: equal times keep the file's order.
    devices.sort_by_key(|device| std::cmp::Reverse(device.last_used));
    let mut seen = std::collections::HashSet::new();
    devices.retain(|device| seen.insert(device.id.clone()));
    devices.truncate(MAX_KNOWN);
    devices
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cast::tests::temp_dir;

    fn ids(store: &KnownDevices) -> Vec<String> {
        store.list().into_iter().map(|d| d.id).collect()
    }

    #[test]
    fn newest_use_first_and_the_oldest_dropped_past_eight() {
        let dir = temp_dir("known-cap");
        let path = dir.join("cast_devices.json");
        let store = KnownDevices::with_path(Some(path.clone()));
        for n in 0..10 {
            store
                .record_at(&format!("dev-{n}"), &format!("Device {n}"), 1000 + n)
                .unwrap();
        }
        let expected: Vec<String> = (2..10).rev().map(|n| format!("dev-{n}")).collect();
        assert_eq!(ids(&store), expected, "eight kept, newest first");

        // A device used again moves to the front and keeps its new name.
        store.record_at("dev-3", "Kitchen", 2000).unwrap();
        assert_eq!(ids(&store)[0], "dev-3");
        assert_eq!(store.list()[0].name, "Kitchen");
        assert_eq!(store.list().len(), MAX_KNOWN);
        store.record_at("dev-new", "New", 2001).unwrap();
        assert!(
            !ids(&store).contains(&"dev-2".to_string()),
            "the oldest use goes"
        );

        // The file holds the same, and reads back in order.
        let reread = KnownDevices::with_path(Some(path.clone()));
        assert_eq!(reread.list(), store.list());
        let text = std::fs::read_to_string(&path).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["version"], 1);
        assert_eq!(value["devices"][0]["id"], "dev-new");
        assert_eq!(value["devices"][0]["last_used"], 2001);
        assert!(!dir.join("cast_devices.json.tmp").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn forget_removes_one_and_an_unknown_id_changes_nothing() {
        let dir = temp_dir("known-forget");
        let path = dir.join("cast_devices.json");
        let store = KnownDevices::with_path(Some(path.clone()));
        store.record_at("a", "A", 1).unwrap();
        store.record_at("b", "B", 2).unwrap();
        assert!(store.contains("a"));
        store.forget("a").unwrap();
        assert_eq!(ids(&store), vec!["b"]);
        assert!(!store.contains("a"));
        let before = std::fs::read_to_string(&path).unwrap();
        store.forget("zzz").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        assert_eq!(
            KnownDevices::with_path(Some(path)).dtos(),
            vec![KnownCastDeviceDto {
                id: "b".into(),
                name: "B".into(),
                last_used: 2
            }]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_unreadable_file_reads_empty_and_is_kept_until_the_next_write() {
        let dir = temp_dir("known-bad");
        let path = dir.join("cast_devices.json");
        std::fs::write(&path, "{ not json").unwrap();
        let store = KnownDevices::with_path(Some(path.clone()));
        assert!(store.list().is_empty());
        assert!(store.dtos().is_empty());
        store.forget("a").unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "{ not json",
            "reading and a no-op forget do not overwrite it"
        );
        store.record_at("a", "A", 5).unwrap();
        assert_eq!(
            KnownDevices::with_path(Some(path)).list(),
            vec![KnownDevice {
                id: "a".into(),
                name: "A".into(),
                last_used: 5
            }]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_hand_edited_file_is_ordered_deduplicated_and_capped() {
        let dir = temp_dir("known-edited");
        let path = dir.join("cast_devices.json");
        let devices: Vec<serde_json::Value> = (0..12)
            .map(|n| serde_json::json!({"id": format!("d{}", n % 10), "name": "N", "last_used": n}))
            .collect();
        std::fs::write(
            &path,
            serde_json::json!({"version": 1, "devices": devices, "extra": true}).to_string(),
        )
        .unwrap();
        let store = KnownDevices::with_path(Some(path));
        let list = store.list();
        assert_eq!(list.len(), MAX_KNOWN);
        assert_eq!(list[0].id, "d1", "the newest use of d1 is 11");
        assert!(list.windows(2).all(|w| w[0].last_used >= w[1].last_used));
        let unique: std::collections::HashSet<_> = list.iter().map(|d| &d.id).collect();
        assert_eq!(unique.len(), list.len());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_bad_id_is_refused_and_names_are_cleaned() {
        let store = KnownDevices::with_path(None);
        store.record("now", "Now").unwrap();
        assert!(
            store.list()[0].last_used > 1_700_000_000,
            "stamped with now"
        );
        assert!(store.record_at("", "A", 1).is_err());
        assert!(store.record_at(&"x".repeat(300), "A", 1).is_err());
        store.record_at("a", " Living\troom ", 1).unwrap();
        assert_eq!(store.list()[0].name, "Living room");
    }
}
