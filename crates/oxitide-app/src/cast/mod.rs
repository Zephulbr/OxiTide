//! TIDAL Connect casting in the app (spec `2026-11-25-oxitide-tidal-connect-design.md`;
//! plan `2026-11-28-v2-m6b-connect.md`, T57 and T63).
//!
//! - [`controller`]: the cast itself (`cast_to`, the stops, the quit's and the exit's
//!   paths, the startup reattach, the phone's casts), over `oxitide-connect`'s adapter;
//! - [`known`]: the known devices (TC-D8), `config\cast_devices.json`;
//! - [`store`] and [`records`]: a running cast for the next start's reattach (TC-D11) and
//!   the cloud queues left to delete (TC-D10), `config\cast.json`;
//! - [`log`]: the preview cast log and its *Copy cast report* (spec §8);
//! - [`discovery`]: the on-demand device browse behind `get_cast_devices` (TC-D8).
//!
//! At startup nothing runs unless `cast.json` exists, and nothing opens a socket unless
//! *Show Connect devices* is on and a browse or a cast was asked for (spec §7). Logs and
//! the cast log never carry a token, the user id, a session or queue id, or a device's
//! address; device names may appear.

pub mod app;
pub mod controller;
pub mod discovery;
pub mod known;
pub mod log;
pub mod records;
pub mod store;

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::config::{ConnectConfig, ConnectOnQuit};

/// How long a browse runs (TC-D8: 5 s, or until `stop_cast_discovery`).
pub const BROWSE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// The event that carries the whole device list while a browse runs.
pub const DEVICES_CHANGED_EVENT: &str = "cast_devices_changed";

/// Settings → Playback → TIDAL Connect (TC-D9). `cast_log` is the effective value: the
/// stored choice, else the build's default (on in a preview, off in a release build).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectSettingsDto {
    pub on_quit: ConnectOnQuit,
    pub show_devices: bool,
    pub cast_log: bool,
}

impl ConnectSettingsDto {
    pub fn from_config(config: &ConnectConfig) -> Self {
        Self {
            on_quit: config.on_quit,
            show_devices: config.show_devices,
            cast_log: config.cast_log_enabled(),
        }
    }

    /// Writes the settings into `config`. Setting the log stores `Some`, so the choice
    /// no longer follows the build.
    pub fn apply(self, config: &mut ConnectConfig) {
        config.on_quit = self.on_quit;
        config.show_devices = self.show_devices;
        config.cast_log = Some(self.cast_log);
    }
}

/// A known device as Settings lists it. `id` is the device's TXT `id` (the UI shows only
/// `name`); `last_used` is Unix seconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KnownCastDeviceDto {
    pub id: String,
    pub name: String,
    pub last_used: i64,
}

/// A device a browse found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CastDeviceDto {
    pub id: String,
    pub name: String,
    pub model: Option<String>,
}

impl CastDeviceDto {
    pub fn from_device(device: &oxitide_connect::Device) -> Self {
        Self {
            id: device.id.as_str().to_string(),
            name: device.name.clone(),
            model: device.model.clone(),
        }
    }
}

/// The app's Connect pieces, one per process (in `AppState`).
pub struct Cast {
    pub known: Arc<known::KnownDevices>,
    pub log: Arc<log::CastLog>,
    pub discovery: Arc<discovery::Discovery>,
    /// The cast (it writes `cast.json`, `cast_devices.json` and the cast log's events).
    pub controller: controller::Controller,
    /// Perf scenario S18's fake device and cloud queue are on (`crate::perf_cast`).
    perf_fake: bool,
}

impl Default for Cast {
    fn default() -> Self {
        if let Some(fake) = crate::perf_cast::active() {
            return Self::for_perf(fake);
        }
        let known = Arc::new(known::KnownDevices::with_path(config_file(
            "cast_devices.json",
        )));
        let log = Arc::new(log::CastLog::with_path(log::cast_log_path()));
        let store = Arc::new(store::CastStore::with_path(config_file("cast.json")));
        Self {
            controller: controller::Controller::new(known.clone(), log.clone(), store),
            known,
            log,
            discovery: Arc::new(discovery::Discovery::new(Arc::new(discovery::MdnsBrowser))),
            perf_fake: false,
        }
    }
}

impl Cast {
    /// Perf scenario S18 (`perf-cast` builds only): the controller finds the fake device
    /// and trusts its test CA; its files stay in the run's temporary folder, out of the
    /// identity's config.
    fn for_perf(fake: &crate::perf_cast::PerfCast) -> Self {
        let dir = fake.dir();
        let known = Arc::new(known::KnownDevices::with_path(Some(
            dir.join("cast_devices.json"),
        )));
        let log = Arc::new(log::CastLog::with_path(Some(dir.join("cast.jsonl"))));
        let store = Arc::new(store::CastStore::with_path(Some(dir.join("cast.json"))));
        Self {
            controller: controller::Controller::with_parts(
                known.clone(),
                log.clone(),
                store,
                fake.finder(),
                fake.options(),
            ),
            known,
            log,
            discovery: Arc::new(discovery::Discovery::new(Arc::new(discovery::MdnsBrowser))),
            perf_fake: true,
        }
    }

    /// Whether this is S18's fake (`crate::perf_cast`).
    pub fn is_perf_fake(&self) -> bool {
        self.perf_fake
    }

    /// A device's name as the app knows it (the known list, else the running browse), for
    /// the connecting phase before the cast's own browse answers.
    pub fn name_hint(&self, id: &str) -> Option<String> {
        self.known
            .list()
            .into_iter()
            .find(|device| device.id == id)
            .map(|device| device.name)
            .or_else(|| {
                self.discovery
                    .devices()
                    .into_iter()
                    .find(|device| device.id == id)
                    .map(|device| device.name)
            })
    }
}

/// `<config dir>/<name>`, beside `config.toml`.
fn config_file(name: &str) -> Option<PathBuf> {
    crate::config::config_path().map(|path| path.with_file_name(name))
}

/// `get_cast_devices`: with *Show Connect devices* off, an empty list at once and no
/// browse (no socket, TC-D9); else the browse's list so far, starting a browse unless one
/// runs (a second call joins it). `emit` receives the full list on each change.
pub fn cast_devices(
    show_devices: bool,
    discovery: &Arc<discovery::Discovery>,
    emit: impl Fn(Vec<CastDeviceDto>) + Send + Sync + 'static,
) -> Result<Vec<CastDeviceDto>, String> {
    if !show_devices {
        return Ok(Vec::new());
    }
    discovery.start(BROWSE_TIMEOUT, emit)
}

/// Writes `text` to `path` through `<name>.tmp` and a rename, as the other state files
/// are written.
pub(crate) fn write_atomic(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// Unix seconds now.
pub(crate) fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Device text kept for a name: control characters become spaces, trimmed, at most
/// [`NAME_MAX_CHARS`] characters (spec §6: device text is shown as text only).
pub(crate) fn clean_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    cleaned.trim().chars().take(NAME_MAX_CHARS).collect()
}

/// The longest device name kept.
pub(crate) const NAME_MAX_CHARS: usize = 100;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    /// A fresh directory under the system temp folder.
    pub(crate) fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "oxitide-cast-{name}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn settings_round_trip_through_the_config_and_store_the_log_choice() {
        let mut config = ConnectConfig::default();
        let shown = ConnectSettingsDto::from_config(&config);
        assert_eq!(shown.on_quit, ConnectOnQuit::Ask);
        assert!(!shown.show_devices);
        assert_eq!(shown.cast_log, crate::identity::CAST_LOG_DEFAULT);

        ConnectSettingsDto {
            on_quit: ConnectOnQuit::Stop,
            show_devices: true,
            cast_log: false,
        }
        .apply(&mut config);
        assert_eq!(config.on_quit, ConnectOnQuit::Stop);
        assert!(config.show_devices);
        assert_eq!(config.cast_log, Some(false), "setting it stores Some");
        assert!(!ConnectSettingsDto::from_config(&config).cast_log);
    }

    #[test]
    fn the_dtos_have_the_shared_wire_shape() {
        let settings = serde_json::to_value(ConnectSettingsDto {
            on_quit: ConnectOnQuit::Leave,
            show_devices: true,
            cast_log: true,
        })
        .unwrap();
        assert_eq!(
            settings,
            serde_json::json!({"on_quit": "leave", "show_devices": true, "cast_log": true})
        );
        let read: ConnectSettingsDto = serde_json::from_value(
            serde_json::json!({"on_quit": "ask", "show_devices": false, "cast_log": false}),
        )
        .unwrap();
        assert_eq!(read.on_quit, ConnectOnQuit::Ask);
        assert!(
            serde_json::from_value::<ConnectSettingsDto>(serde_json::json!({
                "on_quit": "later", "show_devices": false, "cast_log": false
            }))
            .is_err()
        );

        let known = serde_json::to_value(KnownCastDeviceDto {
            id: "fake-device-0001".into(),
            name: "Living room".into(),
            last_used: 1_764_000_000,
        })
        .unwrap();
        assert_eq!(
            known,
            serde_json::json!({"id": "fake-device-0001", "name": "Living room", "last_used": 1_764_000_000})
        );
        let found = serde_json::to_value(CastDeviceDto {
            id: "fake-device-0001".into(),
            name: "Living room".into(),
            model: None,
        })
        .unwrap();
        assert_eq!(
            found,
            serde_json::json!({"id": "fake-device-0001", "name": "Living room", "model": null})
        );
    }

    #[test]
    fn names_lose_control_characters_and_are_capped() {
        assert_eq!(clean_name("  Living\nroom\u{7}  "), "Living room");
        assert_eq!(clean_name(&"x".repeat(500)).chars().count(), NAME_MAX_CHARS);
    }

    #[test]
    fn the_atomic_write_leaves_no_temp_file() {
        let dir = temp_dir("atomic");
        let path = dir.join("sub").join("file.json");
        write_atomic(&path, "{}").unwrap();
        write_atomic(&path, "{\"a\":1}").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"a\":1}");
        assert!(!dir.join("sub").join("file.json.tmp").exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
