//! Scratch folders for tests. (The same file is in each crate that needs it:
//! `oxitide-app`, `oxitide-audio` and `oxitide-local`.)
//!
//! Every folder is under one folder per test process,
//! `%TEMP%/oxitide-tests/<pid>-<start time>/`, so a process id that Windows
//! reuses never hands a test an earlier run's files. A test that cannot remove
//! its folder (a file still open on Windows, a helper that only returns a path,
//! a panic) leaves it there; the first test of a later process removes every
//! run folder an hour old or more. Before this, test folders went straight into
//! `%TEMP%`, and nothing removed the ones a test left: 98,000 folders, 10 GB, in
//! five weeks on the owner's PC.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A run folder this old is a finished run's leftovers. A test process runs for
/// seconds to minutes, and a live one writes to its folder as it goes.
const STALE: Duration = Duration::from_secs(60 * 60);

/// A path under this process's run folder that no other test has used: `name`
/// plus a number. It is not created; the caller creates what it needs.
pub(crate) fn scratch_path(name: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    run_folder().join(format!("{name}-{}", NEXT.fetch_add(1, Ordering::Relaxed)))
}

fn run_folder() -> &'static Path {
    static RUN: OnceLock<PathBuf> = OnceLock::new();
    RUN.get_or_init(|| {
        let base = std::env::temp_dir().join("oxitide-tests");
        sweep(&base, SystemTime::now());
        let started = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let run = base.join(format!("{}-{started}", std::process::id()));
        fs::create_dir_all(&run).expect("create the test run folder");
        run
    })
}

/// Removes the run folders under `base` last written `STALE` or more before `now`.
fn sweep(base: &Path, now: SystemTime) {
    let Ok(entries) = fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        let stale = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .is_ok_and(|modified| now.duration_since(modified).is_ok_and(|age| age >= STALE));
        if stale {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_fresh_and_inside_this_run() {
        let first = scratch_path("same");
        let second = scratch_path("same");
        assert_ne!(first, second);
        assert_eq!(first.parent(), Some(run_folder()));
        assert!(!first.exists(), "the caller creates it");
    }

    #[test]
    fn only_runs_an_hour_old_are_swept() {
        let base = scratch_path("sweep");
        fs::create_dir_all(base.join("old/inner")).unwrap();
        fs::create_dir_all(base.join("live")).unwrap();
        // Seen from an hour after now, both are old; from now, neither is.
        sweep(&base, SystemTime::now());
        assert!(base.join("old").exists() && base.join("live").exists());
        sweep(&base, SystemTime::now() + STALE + Duration::from_secs(5));
        assert!(!base.join("old").exists() && !base.join("live").exists());
        fs::remove_dir_all(&base).unwrap();
    }
}
