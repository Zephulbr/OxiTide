//! Restore (V2-D31): puts a backup set's files back in place.
//!
//! The library must be closed (no writer on `library.db`), and the app restarts
//! after a restore. Before anything changes, every file the restore copies is
//! checked against the set's manifest, and the library copy must pass
//! `quick_check` and be readable by this build. Then the current state is taken
//! as a `restore` set, when the live file reads back. Each file to replace is
//! moved aside as `<name>.replaced-<stamp>` (with its `-wal` and `-shm`) and the
//! set's copy is put in its place. Nothing is deleted. A failure part-way moves
//! the replaced files back, in reverse order.
//!
//! The degraded marker (`library/mod.rs`) is handled in the order its rule needs:
//! the prune runs while the marker still stands, and only then is the marker
//! cleared, if the set that was restored predates it.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::backup::{self, BackupSet, Manifest, Reason, LIBRARY_FILE};
use super::{
    clear_marker, move_database_aside, ops_lock, refuse_on_async_runtime, retention_protection,
    schema, Error, Layout,
};

/// What a restore did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The set that was restored.
    pub set: String,
    /// The `restore` set taken of the state before, when one was taken.
    pub pre_restore_set: Option<String>,
    /// The files copied in from the set, by their names inside it.
    pub restored: Vec<String>,
    /// Where each replaced file was moved (its `.replaced-<stamp>` base).
    pub replaced: Vec<PathBuf>,
}

/// One change a restore made, kept so a failure can undo it.
enum Step {
    /// `target` was moved to `aside`; the restore put the old file back by
    /// moving it again.
    Moved { target: PathBuf, aside: PathBuf },
    /// The set's copy was written to `target`.
    Copied { target: PathBuf },
}

/// Restores `set_name` whole: *Put everything back* (BK-D9). The library must not be
/// open. On success the app should restart. A degraded marker is cleared only when the
/// set predates it. Bringing back single parts is `parts.rs`.
pub fn restore(layout: &Layout, set_name: &str, now: SystemTime) -> Result<Report, Error> {
    refuse_on_async_runtime()?;
    let _ops = ops_lock();
    let set = backup::list_sets(layout)
        .into_iter()
        .find(|set| set.name == set_name)
        .ok_or_else(|| Error::NoSet(set_name.to_owned()))?;
    let manifest = set
        .manifest
        .clone()
        .ok_or_else(|| Error::Refused(format!("{set_name} has no readable manifest")))?;

    // The library copy first, then each protected file the set holds. A file the set
    // does not hold is left as it is.
    let mut plan: Vec<(&str, PathBuf)> = vec![(LIBRARY_FILE, layout.database.clone())];
    for file in &layout.protected {
        if manifest.files.iter().any(|entry| entry.name == file.name) {
            plan.push((file.name, file.path.clone()));
        }
    }

    // Nothing has changed yet: every file must match the manifest, and the
    // library copy must be a database this build can read.
    for (name, _) in &plan {
        verify_entry(&set.path, name, &manifest)?;
    }
    let copy = backup::check_copy(&set.path.join(LIBRARY_FILE))
        .map_err(|error| Error::Refused(format!("the set's library copy: {error}")))?;
    if copy.schema_version > schema::supported_version() {
        return Err(Error::Refused(format!(
            "{set_name} was written by a newer build (schema {})",
            copy.schema_version
        )));
    }

    // The state before the restore, when the live library reads back. A damaged
    // or empty file is kept by the moves below instead, so the restore can still
    // replace it.
    let pre_restore = if snapshot_readable(&layout.database) {
        Some(backup::create_set_locked(layout, Reason::Restore, now)?)
    } else {
        None
    };

    let stamp = backup::stamp(now);
    let mut steps = Vec::new();
    match apply(&set, &plan, &stamp, &mut steps) {
        Ok(replaced) => {
            // The prune runs while the marker still stands, so the sets it covers are
            // kept in this call too. Only then is the marker cleared, and only when the
            // set that was restored predates it.
            let protection = retention_protection(layout);
            let mut protect = vec![set.name.clone()];
            protect.extend(pre_restore.as_ref().map(|taken| taken.name.clone()));
            let protect_refs: Vec<&str> = protect.iter().map(String::as_str).collect();
            backup::prune_locked(layout, &protect_refs);
            if set
                .created_at
                .is_some_and(|created| protection.clears_on_restore(created))
            {
                clear_marker(layout);
            }
            Ok(Report {
                set: set.name,
                pre_restore_set: pre_restore.map(|taken| taken.name),
                restored: plan.iter().map(|(name, _)| (*name).to_owned()).collect(),
                replaced,
            })
        }
        Err(source) => {
            let rolled_back = roll_back(steps);
            Err(Error::Restore {
                source: Box::new(source),
                rolled_back,
            })
        }
    }
}

/// Whether the live library is a non-empty file that passes `quick_check`, so a
/// `restore` set of it can be taken.
fn snapshot_readable(path: &Path) -> bool {
    let non_empty = fs::metadata(path).is_ok_and(|meta| meta.len() > 0);
    non_empty
        && backup::open_read_only(path)
            .is_ok_and(|connection| matches!(backup::quick_check(&connection), Ok(None)))
}

/// The file the set holds under `name`, which must match the manifest's size and SHA-256.
pub(super) fn verify_entry(set: &Path, name: &str, manifest: &Manifest) -> Result<Vec<u8>, Error> {
    let entry = manifest
        .files
        .iter()
        .find(|entry| entry.name == name)
        .ok_or_else(|| Error::Refused(format!("the manifest lists no {name}")))?;
    let path = set.join(name);
    let bytes = fs::read(&path).map_err(|source| Error::io(&path, source))?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) != entry.bytes
        || backup::sha256_hex(&bytes) != entry.sha256
    {
        return Err(Error::Refused(format!(
            "{name} in the set does not match its manifest"
        )));
    }
    Ok(bytes)
}

/// Whether `restore` would accept the set, for the Settings list (V2-D31): every
/// file its manifest lists matches it, and the library copy passes `quick_check`
/// with a schema this build reads. The text says why it would not.
pub(super) fn check_set(set: &BackupSet) -> Result<(), String> {
    let manifest = set
        .manifest
        .as_ref()
        .ok_or_else(|| "the manifest is missing or does not read".to_owned())?;
    if set.reason.is_none() || set.created_at.is_none() {
        return Err("the name is not a backup set's".to_owned());
    }
    for entry in &manifest.files {
        verify_entry(&set.path, &entry.name, manifest).map_err(|error| error.to_string())?;
    }
    let copy =
        backup::check_copy(&set.path.join(LIBRARY_FILE)).map_err(|error| error.to_string())?;
    if copy.schema_version > schema::supported_version() {
        return Err(format!(
            "written by a newer build (schema {})",
            copy.schema_version
        ));
    }
    Ok(())
}

/// Moves each target aside and copies the set's file in. Every change is
/// recorded in `steps` before the next one starts.
fn apply(
    set: &BackupSet,
    plan: &[(&str, PathBuf)],
    stamp: &str,
    steps: &mut Vec<Step>,
) -> Result<Vec<PathBuf>, Error> {
    let suffix = format!("replaced-{stamp}");
    let mut replaced = Vec::new();
    for (name, target) in plan {
        if let Some(aside) = move_database_aside(target, &suffix)? {
            steps.push(Step::Moved {
                target: target.clone(),
                aside: aside.clone(),
            });
            replaced.push(aside);
        }
        backup::copy_into_place(&set.path.join(name), target)?;
        steps.push(Step::Copied {
            target: target.clone(),
        });
    }
    Ok(replaced)
}

/// Replaces each target with its text, all of them or none (BK-D11: the queue, settings
/// and sources of a part restore). The caller has already taken the pre-restore set, which
/// holds the old files, so the copies moved aside are removed once every target is in place.
pub(super) fn replace_files(files: &[(PathBuf, Vec<u8>)], now: SystemTime) -> Result<(), Error> {
    let suffix = format!("replaced-{}", backup::stamp(now));
    let mut steps = Vec::new();
    let written = files.iter().try_for_each(|(target, bytes)| {
        // Staged before the live file moves, so the target is missing only for the
        // moment between two renames.
        let staged = super::with_suffix(target, ".restore.tmp");
        let _ = fs::remove_file(&staged);
        backup::write_synced(&staged, bytes)?;
        if let Some(aside) = move_database_aside(target, &suffix)? {
            steps.push(Step::Moved {
                target: target.clone(),
                aside,
            });
        }
        fs::rename(&staged, target).map_err(|error| {
            let _ = fs::remove_file(&staged);
            Error::io(target, error)
        })?;
        steps.push(Step::Copied {
            target: target.clone(),
        });
        Ok(())
    });
    if let Err(source) = written {
        let rolled_back = roll_back(steps);
        return Err(Error::Restore {
            source: Box::new(source),
            rolled_back,
        });
    }
    for step in &steps {
        if let Step::Moved { aside, .. } = step {
            if let Err(error) = fs::remove_file(aside) {
                tracing::warn!(path = %aside.display(), "could not remove a replaced file: {error}");
            }
        }
    }
    Ok(())
}

/// Undoes the recorded changes, last first. Returns whether every step undid
/// cleanly. A step that fails is logged; the replaced files stay where they are,
/// still named `.replaced-<stamp>`.
fn roll_back(steps: Vec<Step>) -> bool {
    let mut complete = true;
    for step in steps.into_iter().rev() {
        let result = match &step {
            Step::Copied { target } => match fs::remove_file(target) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(Error::io(target, error)),
            },
            Step::Moved { target, aside } => {
                super::move_with_sidecars(aside, target).map_err(|error| Error::io(target, error))
            }
        };
        if let Err(error) = result {
            complete = false;
            tracing::error!("restore rollback failed: {error}");
        }
    }
    complete
}

#[cfg(test)]
mod tests {
    use super::super::testing::{
        add_favorite, bytes_of, day, favorites_in, library_with_playlist,
        replace_library_with_a_newer_file, Scratch,
    };
    use super::super::{open, Library};
    use super::*;

    /// A library with favorites A and B, and a daily set of it with the state
    /// files the scratch folder holds.
    fn library_and_set(scratch: &Scratch, layout: &Layout) -> BackupSet {
        std::fs::write(scratch.config().join("config.toml"), "theme = \"v1\"\n").expect("config");
        std::fs::write(scratch.config().join("session.json"), "{\"queue\":[1]}").expect("session");
        std::fs::write(scratch.config().join("history.jsonl"), "{\"n\":1}\n").expect("history");
        std::fs::write(
            scratch.root().join("cache").join("track_flags.json"),
            "{\"flags\":1}",
        )
        .expect("flags");
        {
            let library = open(layout, day(0)).expect("open");
            add_favorite(&library, "local:aaaa");
            add_favorite(&library, "local:bbbb");
        }
        backup::take_set(layout, Reason::Daily, day(0)).expect("the set")
    }

    #[test]
    fn a_restore_round_trip_brings_back_the_old_rows_and_keeps_the_replaced_files() {
        let scratch = Scratch::new("round-trip");
        let layout = scratch.layout();
        let set = library_and_set(&scratch, &layout);
        {
            let library = open(&layout, day(1)).expect("open");
            add_favorite(&library, "local:cccc");
        }
        std::fs::write(scratch.config().join("config.toml"), "theme = \"v2\"\n").expect("edit");
        let before_restore = bytes_of(&layout.database).expect("the live file");

        let report = restore(&layout, &set.name, day(1)).expect("restore");
        assert_eq!(report.set, set.name);
        assert!(
            report.pre_restore_set.is_some(),
            "a restore set was taken first"
        );
        let restored: Vec<&str> = report.restored.iter().map(String::as_str).collect();
        assert_eq!(
            restored,
            [
                "library.db",
                "history.jsonl",
                "track_flags.json",
                "session.json",
                "config.toml"
            ]
        );

        assert_eq!(favorites_in(&layout.database), ["local:aaaa", "local:bbbb"]);
        assert_eq!(
            std::fs::read_to_string(scratch.config().join("config.toml")).expect("config"),
            "theme = \"v1\"\n"
        );
        let replaced = report
            .replaced
            .iter()
            .find(|path| {
                path.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("library.db.replaced-"))
            })
            .expect("the live library was moved aside");
        assert_eq!(
            bytes_of(replaced),
            Some(before_restore),
            "kept byte for byte"
        );
        let replaced_config = report
            .replaced
            .iter()
            .find(|path| {
                path.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("config.toml.replaced-"))
            })
            .expect("the config was moved aside");
        assert_eq!(
            std::fs::read_to_string(replaced_config).expect("kept"),
            "theme = \"v2\"\n"
        );
        assert!(
            backup::list_sets(&layout)
                .iter()
                .any(|set| set.reason == Some(Reason::Restore)),
            "the pre-restore set is listed"
        );
    }

    #[test]
    fn a_restore_that_fails_midway_puts_the_current_files_back() {
        let scratch = Scratch::new("midway");
        let layout = scratch.layout();
        let set = library_and_set(&scratch, &layout);
        {
            let library = open(&layout, day(1)).expect("open");
            add_favorite(&library, "local:cccc");
        }
        let live_library = bytes_of(&layout.database).expect("the live file");
        std::fs::write(scratch.config().join("config.toml"), "theme = \"v2\"\n").expect("edit");
        // The copy of config.toml stages through `config.toml.tmp`; a folder
        // there makes that copy fail after the library has been replaced.
        std::fs::create_dir_all(scratch.config().join("config.toml.tmp")).expect("blocker");

        let error = restore(&layout, &set.name, day(1)).expect_err("the restore must fail");
        match error {
            Error::Restore { rolled_back, .. } => assert!(rolled_back, "every step undone"),
            other => panic!("expected a restore failure, got {other:?}"),
        }
        assert_eq!(
            bytes_of(&layout.database),
            Some(live_library),
            "the library is back"
        );
        assert_eq!(
            favorites_in(&layout.database),
            ["local:aaaa", "local:bbbb", "local:cccc"]
        );
        assert_eq!(
            std::fs::read_to_string(scratch.config().join("config.toml")).expect("config"),
            "theme = \"v2\"\n",
            "the config is back"
        );
        let stray = std::fs::read_dir(scratch.config())
            .expect("list")
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".replaced-"))
            .count();
        assert_eq!(stray, 0, "nothing is left under a replaced name");
    }

    #[test]
    fn a_restore_refuses_a_set_that_does_not_match_its_manifest() {
        let scratch = Scratch::new("tampered");
        let layout = scratch.layout();
        let set = library_and_set(&scratch, &layout);
        std::fs::write(scratch.config().join("config.toml"), "theme = \"v2\"\n").expect("edit");
        std::fs::write(set.path.join("config.toml"), "theme = \"tampered\"\n").expect("tamper");
        let before = bytes_of(&layout.database).expect("live");

        let error = restore(&layout, &set.name, day(1)).expect_err("refused");
        assert!(matches!(error, Error::Refused(_)), "{error:?}");
        assert_eq!(bytes_of(&layout.database), Some(before), "nothing changed");
    }

    #[test]
    fn replacing_files_is_all_or_nothing_and_leaves_no_old_copies() {
        let scratch = Scratch::new("replace-files");
        let session = scratch.config().join("session.json");
        let config = scratch.config().join("config.toml");
        std::fs::write(&session, "old queue").expect("session");
        std::fs::write(&config, "old settings").expect("config");
        // A folder where the second file is staged: the first one must come back.
        let blocker = scratch.config().join("config.toml.restore.tmp");
        std::fs::create_dir_all(&blocker).expect("blocker");
        let files = [
            (session.clone(), b"new queue".to_vec()),
            (config.clone(), b"new settings".to_vec()),
        ];
        let read = |path: &Path| std::fs::read_to_string(path).expect("read");

        let error = replace_files(&files, day(1)).expect_err("the second file fails");
        assert!(
            matches!(
                error,
                Error::Restore {
                    rolled_back: true,
                    ..
                }
            ),
            "{error:?}"
        );
        assert_eq!(
            (read(&session), read(&config)),
            ("old queue".into(), "old settings".into())
        );

        std::fs::remove_dir(&blocker).expect("unblock");
        replace_files(&files, day(1)).expect("replaced");
        assert_eq!(
            (read(&session), read(&config)),
            ("new queue".into(), "new settings".into())
        );
        let names: Vec<String> = std::fs::read_dir(scratch.config())
            .expect("list")
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.len(), 2, "no old or staged copy is left: {names:?}");
    }

    #[test]
    fn a_failed_pre_restore_set_stops_the_restore_before_anything_moves() {
        let scratch = Scratch::new("no-pre-set");
        let layout = scratch.layout();
        let set = library_and_set(&scratch, &layout);
        let before = bytes_of(&layout.database).expect("live");
        // Only the restore's own view has an unreadable protected path, so the
        // pre-restore set cannot be built.
        let mut blocked = layout.clone();
        blocked.protected.push(super::super::ProtectedFile {
            name: "session.json",
            path: scratch.root().to_path_buf(),
        });

        let error = restore(&blocked, &set.name, day(1)).expect_err("fails");
        assert!(matches!(error, Error::Io { .. }), "{error:?}");
        assert_eq!(
            bytes_of(&layout.database),
            Some(before),
            "the live file is untouched"
        );
    }

    #[test]
    fn a_set_written_by_a_newer_schema_is_refused() {
        const NEWER: &[oxitide_local::db::Migration] = &[
            oxitide_local::db::Migration {
                version: 1,
                sql: schema::V1,
            },
            oxitide_local::db::Migration {
                version: 2,
                sql: schema::V2,
            },
            oxitide_local::db::Migration {
                version: 3,
                sql: schema::V3,
            },
            oxitide_local::db::Migration {
                version: 4,
                sql: "CREATE TABLE future (x INTEGER);",
            },
        ];
        let scratch = Scratch::new("newer-set");
        let layout = scratch.layout();
        let library: Library = super::super::open_with(&layout, NEWER, day(0)).expect("v2");
        drop(library);
        let set = backup::take_set(&layout, Reason::Daily, day(0)).expect("set");
        let before = bytes_of(&layout.database).expect("live");

        let error = restore(&layout, &set.name, day(1)).expect_err("refused");
        assert!(matches!(error, Error::Refused(message) if message.contains("newer build")));
        assert_eq!(bytes_of(&layout.database), Some(before));
    }

    #[test]
    fn a_missing_set_is_reported_by_name() {
        let scratch = Scratch::new("no-set");
        let layout = scratch.layout();
        let error = restore(&layout, "20270101T000000Z-daily", day(0)).expect_err("no such set");
        assert!(matches!(error, Error::NoSet(name) if name == "20270101T000000Z-daily"));
    }

    #[test]
    fn restoring_a_copy_from_before_the_marker_clears_it() {
        let scratch = Scratch::new("marker");
        let layout = scratch.layout();
        // The set is from day 0 and the marker's `since` is a day later.
        let set = library_and_set(&scratch, &layout);
        let since = backup::rfc3339(day(1));
        std::fs::write(
            layout.marker(),
            format!(
                r#"{{"version":1,"since":"{since}","kind":"lost","reason":"x","moved_to":null}}"#
            ),
        )
        .expect("marker");
        restore(&layout, &set.name, day(2)).expect("restore");
        assert!(!layout.marker().exists());
    }

    /// Eight daily sets from before the library degrades, then the degraded start (a
    /// newer file, so the library starts empty and writes the marker) and one daily
    /// copy of the degraded library. Returns the names of the eight, oldest first,
    /// and the name of the copy.
    fn degraded_with_eight_older_sets(layout: &Layout) -> (Vec<String>, String) {
        drop(library_with_playlist(layout));
        let mut older = Vec::new();
        for when in 0..8 {
            older.push(
                backup::create_set_locked(layout, Reason::Daily, day(when))
                    .expect("a set")
                    .name,
            );
        }
        replace_library_with_a_newer_file(layout);
        drop(open(layout, day(8)).expect("the degraded start"));
        let after = backup::run_daily(layout, day(9))
            .expect("daily")
            .expect("due");
        (older, after.name)
    }

    fn names(layout: &Layout) -> Vec<String> {
        backup::list_sets(layout)
            .into_iter()
            .map(|set| set.name)
            .collect()
    }

    #[test]
    fn a_manual_restore_from_after_since_keeps_the_marker_and_the_older_sets() {
        let scratch = Scratch::new("manual-after");
        let layout = scratch.layout();
        let (older, after) = degraded_with_eight_older_sets(&layout);
        restore(&layout, &after, day(10)).expect("restore");
        assert!(
            layout.marker().exists(),
            "a copy from after `since` keeps the marker"
        );
        let kept = names(&layout);
        for name in &older {
            assert!(kept.contains(name), "{name} predates `since` and is kept");
        }
    }

    #[test]
    fn a_manual_restore_from_before_since_clears_the_marker_after_its_prune() {
        let scratch = Scratch::new("manual-before");
        let layout = scratch.layout();
        let (older, _after) = degraded_with_eight_older_sets(&layout);
        restore(&layout, &older[0], day(10)).expect("restore");
        assert!(
            !layout.marker().exists(),
            "a copy from before `since` clears the marker"
        );
        let kept = names(&layout);
        for name in &older {
            assert!(
                kept.contains(name),
                "{name} is kept: the prune ran while the marker stood"
            );
        }
    }

    #[test]
    fn an_unreadable_marker_never_clears_on_restore() {
        let scratch = Scratch::new("unreadable-marker");
        let layout = scratch.layout();
        let set = library_and_set(&scratch, &layout);
        std::fs::write(layout.marker(), b"not json at all").expect("marker");
        restore(&layout, &set.name, day(1)).expect("restore");
        assert!(
            layout.marker().exists(),
            "a marker that does not read is never cleared by a restore"
        );
    }
}
