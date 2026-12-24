//! Earlier OxiTide data in the data root (BK-D14): the copies of the 1.x config folder the
//! first 2.0 start made (`config.v1-backup-<date>`, `migrate.rs`), and the 2.0 data 1.2.1
//! set aside when the user went back to 1.x (`v2-set-aside-<date>`, `going_back.rs`).
//!
//! The app never deletes either by itself. Only a folder this module lists can be deleted,
//! and it is renamed first, so half a folder is never taken for a whole one.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::backup::folder_bytes;
use super::Error;
use crate::going_back::SET_ASIDE_PREFIX;
use crate::migrate;

const REMOVING_SUFFIX: &str = ".removing";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// The 1.x data, copied before the move to 2.0. Its queue and settings can come in.
    V1Copy,
    /// 2.0's data from before the user went back to 1.x.
    V2SetAside,
}

/// One folder of earlier data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EarlierDto {
    pub name: String,
    pub kind: Kind,
    /// RFC 3339, UTC. A set-aside folder says its day only, given as noon.
    pub at: Option<String>,
    pub bytes: u64,
    /// What a 1.x copy holds, as far as it can be brought in.
    pub settings: bool,
    pub history: bool,
    pub queue: bool,
}

/// What a folder's name says it is, and its day.
fn kind_of(name: &str) -> Option<(Kind, String)> {
    let day = |prefix| migrate::parse_dated_name(name, prefix).map(|(day, _)| day);
    day(migrate::BACKUP_PREFIX)
        .map(|day| (Kind::V1Copy, day))
        .or_else(|| day(SET_ASIDE_PREFIX).map(|day| (Kind::V2SetAside, day)))
}
/// Every folder of earlier data in `root`, newest first.
pub fn list(root: &Path) -> Vec<EarlierDto> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut found: Vec<(String, EarlierDto)> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let (kind, day) = kind_of(&name)?;
            let path = entry.path();
            let has = |file: &str| kind == Kind::V1Copy && path.join(file).is_file();
            let made = (kind == Kind::V1Copy).then(|| created_at(&path)).flatten();
            let dto = EarlierDto {
                kind,
                at: Some(made.unwrap_or_else(|| format!("{day}T12:00:00Z"))),
                bytes: folder_bytes(&path),
                settings: has("config.toml"),
                history: has("history.jsonl"),
                queue: has("session.json"),
                name,
            };
            Some((day, dto))
        })
        .collect();
    found.sort_by(|a, b| (&b.0, &b.1.name).cmp(&(&a.0, &a.1.name)));
    found.into_iter().map(|(_, dto)| dto).collect()
}

/// When a 1.x copy says it was made.
fn created_at(copy: &Path) -> Option<String> {
    let bytes = fs::read(copy.join(migrate::MANIFEST_FILE)).ok()?;
    let manifest: migrate::Manifest = serde_json::from_slice(&bytes).ok()?;
    Some(manifest.created_at)
}

/// The folder `name` in `root`, when [`list`] would list it. A name from the UI never
/// reaches the disk otherwise.
pub fn folder(root: &Path, name: &str) -> Result<PathBuf, Error> {
    let path = root.join(name);
    let ours = kind_of(name).is_some() && fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir());
    ours.then_some(path)
        .ok_or_else(|| Error::NoSet(name.to_owned()))
}

/// Whether the release build's first run has finished with these folders (`migrate.rs` leaves
/// its marker last). A preview build never moves data here.
pub fn move_finished(root: &Path) -> bool {
    crate::identity::IMPORTS_RELEASE_DATA || root.join(migrate::MARKER_FILE).is_file()
}

/// Deletes the folder `name` for good, and any such deletion that did not finish before.
/// Until the first run has finished (`moved`) nothing goes: a run that failed is tried again
/// at the next start, and the folder may be the only copy of the data it takes.
pub fn delete(root: &Path, name: &str, moved: bool) -> Result<(), Error> {
    let path = folder(root, name)?;
    if !moved {
        return Err(Error::Locked("the move to 2.0 has not finished"));
    }
    remove_leftovers(root);
    let removing = root.join(format!("{name}{REMOVING_SUFFIX}"));
    fs::rename(&path, &removing).map_err(|error| Error::io(&path, error))?;
    fs::remove_dir_all(&removing).map_err(|error| Error::io(&removing, error))?;
    tracing::info!(folder = %name, "earlier OxiTide data deleted by the user");
    Ok(())
}

fn remove_leftovers(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let ours = name
            .strip_suffix(REMOVING_SUFFIX)
            .is_some_and(|stem| kind_of(stem).is_some());
        if ours && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            if let Err(error) = fs::remove_dir_all(entry.path()) {
                tracing::warn!(folder = %name, "could not remove: {error}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Scratch;
    use super::*;

    fn folder_with(root: &Path, name: &str, files: &[&str]) {
        fs::create_dir_all(root.join(name)).expect("folder");
        for file in files {
            fs::write(root.join(name).join(file), b"12345").expect("file");
        }
    }

    #[test]
    fn both_kinds_are_listed_newest_first_and_nothing_else_is() {
        let scratch = Scratch::new("earlier-list");
        let root = scratch.root();
        folder_with(
            root,
            "config.v1-backup-2026-12-02",
            &["config.toml", "history.jsonl"],
        );
        folder_with(root, "config.v1-backup-2026-12-20-2", &["session.json"]);
        folder_with(root, "v2-set-aside-2026-12-19", &["migration.json"]);
        folder_with(root, "config.v1-backup-2026-12-02.partial", &[]);
        folder_with(root, "v2-set-aside-notes", &[]);
        folder_with(root, "backups", &[]);

        let found = list(root);
        let names: Vec<&str> = found.iter().map(|dto| dto.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "config.v1-backup-2026-12-20-2",
                "v2-set-aside-2026-12-19",
                "config.v1-backup-2026-12-02"
            ]
        );
        let copy = &found[2];
        assert_eq!(
            (
                copy.kind,
                copy.settings,
                copy.history,
                copy.queue,
                copy.bytes
            ),
            (Kind::V1Copy, true, true, false, 10)
        );
        assert_eq!(
            copy.at.as_deref(),
            Some("2026-12-02T12:00:00Z"),
            "no manifest"
        );
        assert_eq!(found[1].kind, Kind::V2SetAside);
    }

    #[test]
    fn delete_takes_only_a_listed_folder() {
        let scratch = Scratch::new("earlier-delete");
        let root = scratch.root();
        folder_with(root, "config.v1-backup-2026-12-02", &["config.toml"]);
        folder_with(root, "v2-set-aside-2026-12-19.removing", &["left"]);
        for name in [
            "config",
            "..",
            "",
            "config.v1-backup-2026-12-02/..",
            "backups",
            "v2-set-aside-2026-12-19",
        ] {
            assert!(delete(root, name, true).is_err(), "{name:?} is refused");
        }
        assert!(root.join("config").is_dir());

        assert!(delete(root, "config.v1-backup-2026-12-02", false).is_err());
        delete(root, "config.v1-backup-2026-12-02", true).expect("deleted");
        assert!(list(root).is_empty());
        assert!(
            !root.join("v2-set-aside-2026-12-19.removing").exists(),
            "an unfinished deletion is finished"
        );
    }
}
