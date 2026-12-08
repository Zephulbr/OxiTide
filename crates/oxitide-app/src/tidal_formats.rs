//! The real formats of the TIDAL tracks played here (UP-D4, plan
//! `2026-12-08-v2-ui-polish.md`).
//!
//! TIDAL's catalogue says only a track's tier (`LOSSLESS`, `HIRES_LOSSLESS`);
//! the bit depth and sample rate arrive with a stream. Track lists in detailed
//! mode show the real format of a track once it has played at its tier, and the
//! tier's standard spec until then. Nothing is fetched to fill them.
//!
//! The record is `<config dir>/tidal_formats.jsonl`, one JSON line per learned
//! format, appended from the engine's event relay (never the audio thread).
//! Reading it keeps the last line per track and the newest [`CAP`] tracks; a
//! file that grew past twice that is rewritten in that shape when it is read.
//! A damaged line is skipped. It is a cache: losing it loses only detail.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use oxitide_core::Quality;
use serde::{Deserialize, Serialize};

/// The most tracks kept.
pub const CAP: usize = 20_000;

/// One track's format as a stream reported it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownFormat {
    /// The TIDAL track id (the ref's id part).
    pub id: String,
    /// The tier the stream was served at.
    pub tier: Quality,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codec: Option<String>,
    pub bit_depth: u16,
    pub sample_rate: u32,
}

fn formats_path() -> Option<PathBuf> {
    crate::config::config_path().map(|path| path.with_file_name("tidal_formats.jsonl"))
}

struct Known {
    /// Track id → (when it was learned, in file order; its format).
    by_id: HashMap<String, (u64, KnownFormat)>,
    next: u64,
    /// Lines in the file, to know when it is worth rewriting.
    lines: usize,
}

pub struct TidalFormats {
    path: Option<PathBuf>,
    known: OnceLock<Mutex<Known>>,
}

impl Default for TidalFormats {
    fn default() -> Self {
        Self::with_path(formats_path())
    }
}

impl TidalFormats {
    pub fn with_path(path: Option<PathBuf>) -> Self {
        Self {
            path,
            known: OnceLock::new(),
        }
    }

    fn known(&self) -> &Mutex<Known> {
        self.known.get_or_init(|| {
            let text = self
                .path
                .as_ref()
                .and_then(|path| fs::read_to_string(path).ok())
                .unwrap_or_default();
            let mut known = Known {
                by_id: HashMap::new(),
                next: 0,
                lines: 0,
            };
            for line in text.lines().filter(|line| !line.trim().is_empty()) {
                known.lines += 1;
                if let Ok(format) = serde_json::from_str::<KnownFormat>(line) {
                    known.by_id.insert(format.id.clone(), (known.next, format));
                    known.next += 1;
                }
            }
            trim(&mut known.by_id);
            if known.lines > CAP * 2 || (known.lines > known.by_id.len() * 2 && known.lines > 64) {
                self.rewrite(&mut known);
            }
            Mutex::new(known)
        })
    }

    /// Every known format, oldest first.
    pub fn all(&self) -> Vec<KnownFormat> {
        let known = self.known().lock().unwrap();
        let mut list: Vec<_> = known.by_id.values().cloned().collect();
        list.sort_by_key(|(at, _)| *at);
        list.into_iter().map(|(_, format)| format).collect()
    }

    /// Learn a track's format. Appends a line only when it is new or changed.
    /// Returns whether it did.
    pub fn record(&self, format: KnownFormat) -> bool {
        if format.id.is_empty() || format.bit_depth == 0 || format.sample_rate == 0 {
            return false;
        }
        let mut known = self.known().lock().unwrap();
        if known.by_id.get(&format.id).map(|(_, old)| old) == Some(&format) {
            return false;
        }
        let at = known.next;
        known.next += 1;
        known.by_id.insert(format.id.clone(), (at, format.clone()));
        trim(&mut known.by_id);
        known.lines += 1;
        if known.lines > CAP * 2 {
            self.rewrite(&mut known);
        } else {
            self.append(&format);
        }
        true
    }

    fn append(&self, format: &KnownFormat) {
        let Some(path) = &self.path else { return };
        let Ok(line) = serde_json::to_string(format) else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{line}");
        }
    }

    /// The file as the newest [`CAP`] tracks, one line each, oldest first.
    fn rewrite(&self, known: &mut Known) {
        let Some(path) = &self.path else { return };
        let mut list: Vec<_> = known.by_id.values().collect();
        list.sort_by_key(|(at, _)| *at);
        let mut text = String::new();
        for (_, format) in &list {
            if let Ok(line) = serde_json::to_string(format) {
                text.push_str(&line);
                text.push('\n');
            }
        }
        let tmp = path.with_extension("jsonl.tmp");
        if fs::write(&tmp, text).is_ok() && fs::rename(&tmp, path).is_ok() {
            known.lines = list.len();
        }
    }
}

/// Keep the newest [`CAP`] tracks.
fn trim(by_id: &mut HashMap<String, (u64, KnownFormat)>) {
    if by_id.len() <= CAP {
        return;
    }
    let mut order: Vec<u64> = by_id.values().map(|(at, _)| *at).collect();
    order.sort_unstable();
    let cutoff = order[by_id.len() - CAP];
    by_id.retain(|_, (at, _)| *at >= cutoff);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let dir = crate::test_dirs::scratch_path(&format!("tidal-formats-{name}"));
        fs::create_dir_all(&dir).unwrap();
        dir.join("tidal_formats.jsonl")
    }

    fn format(id: &str, bits: u16, rate: u32) -> KnownFormat {
        KnownFormat {
            id: id.into(),
            tier: Quality::Max,
            codec: Some("flac".into()),
            bit_depth: bits,
            sample_rate: rate,
        }
    }

    #[test]
    fn a_learned_format_survives_a_restart_and_a_repeat_writes_nothing() {
        let path = temp_path("restart");
        let store = TidalFormats::with_path(Some(path.clone()));
        assert!(store.record(format("1", 24, 96_000)));
        assert!(!store.record(format("1", 24, 96_000)));
        assert!(store.record(format("2", 24, 48_000)));
        assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), 2);

        let again = TidalFormats::with_path(Some(path.clone()));
        assert_eq!(
            again.all(),
            vec![format("1", 24, 96_000), format("2", 24, 48_000)]
        );
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_last_line_wins_and_a_damaged_line_is_skipped() {
        let path = temp_path("damaged");
        let mut text = String::new();
        text.push_str(&serde_json::to_string(&format("1", 16, 44_100)).unwrap());
        text.push_str("\n{not json\n");
        text.push_str(&serde_json::to_string(&format("1", 24, 192_000)).unwrap());
        text.push('\n');
        fs::write(&path, text).unwrap();
        let store = TidalFormats::with_path(Some(path.clone()));
        assert_eq!(store.all(), vec![format("1", 24, 192_000)]);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn nothing_unknown_is_learned() {
        let store = TidalFormats::with_path(None);
        assert!(!store.record(format("", 24, 96_000)));
        assert!(!store.record(format("1", 0, 96_000)));
        assert!(!store.record(format("1", 24, 0)));
        assert!(store.all().is_empty());
    }

    #[test]
    fn only_the_newest_tracks_are_kept_and_a_long_file_is_rewritten() {
        let path = temp_path("cap");
        let mut text = String::new();
        for id in 0..(CAP + 10) {
            text.push_str(&serde_json::to_string(&format(&id.to_string(), 24, 96_000)).unwrap());
            text.push('\n');
        }
        // The same tracks again: the file now has more than twice the cap.
        for id in 0..(CAP + 10) {
            text.push_str(&serde_json::to_string(&format(&id.to_string(), 16, 44_100)).unwrap());
            text.push('\n');
        }
        fs::write(&path, text).unwrap();
        let store = TidalFormats::with_path(Some(path.clone()));
        let all = store.all();
        assert_eq!(all.len(), CAP);
        assert_eq!(all[0].id, "10");
        assert_eq!(all[0].bit_depth, 16);
        assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), CAP);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
