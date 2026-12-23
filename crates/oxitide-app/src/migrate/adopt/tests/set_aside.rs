//! Coming back to 2.0 (BK-D5), over the real round trip: a 1.x root is
//! converted by the first run, used by 2.0, taken back to 1.x by 1.2.1's own
//! code (`going_back.rs`), used there, and started by 2.0 again.

use super::*;
use crate::going_back::{self, Choice};

const DAY: u64 = 86_400;
/// 2.0 last wrote its data a day after the conversion (2026-11-30)…
const USED_SECS: u64 = NOW_SECS + DAY;
/// …1.2.1 set it aside on 2026-12-01…
const BACK_SECS: u64 = NOW_SECS + 2 * DAY;
/// …1.x last wrote on 2026-12-03, and 2.0 is back on 2026-12-05.
const ONE_SECS: u64 = NOW_SECS + 4 * DAY;
const RETURN_SECS: u64 = NOW_SECS + 6 * DAY;
const SET_ASIDE: &str = "v2-set-aside-2026-12-01";
const RETURN_BACKUP: &str = "config.v1-backup-2026-12-05";

const V2_REMOTE: &str = r#"{"version":1,"devices":[{"name":"paired in 2.0"}]}"#;
const V1_REMOTE: &str = r#"{"version":1,"devices":[{"name":"paired in 1.x"}]}"#;
const V2_UPDATES: &str = r#"{"notes_seen":"2.0.0"}"#;
const FORMATS: &str =
    "{\"id\":\"42\",\"tier\":\"LOSSLESS\",\"bit_depth\":16,\"sample_rate\":44100}\n";

struct RoundTrip {
    temp: Temp,
    root: PathBuf,
}

impl RoundTrip {
    /// On 1.x again, which has not been used since.
    fn back_on_1x(tag: &str) -> Self {
        let trip = Self::on_2(tag);
        trip.go_back(Choice::PutBack);
        trip
    }

    /// On 1.x again, and used there.
    fn new(tag: &str) -> Self {
        let trip = Self::back_on_1x(tag);
        trip.use_1x();
        trip
    }

    /// 1.x data that 2.0 converted, then used.
    fn on_2(tag: &str) -> Self {
        let temp = Temp::new(tag);
        let root = temp.path().join("OxiTide");
        fs::create_dir_all(&root).unwrap();
        fill_v1(&root);
        run_if_needed(&root, None, now()).unwrap().unwrap();
        let trip = Self { temp, root };
        trip.use_2();
        trip
    }

    /// The same folder again, file times included, without redoing the steps
    /// that made it (each one syncs its files).
    fn copy(&self, tag: &str) -> Self {
        let temp = Temp::new(tag);
        let root = temp.path().join("OxiTide");
        let mut stack = vec![(self.root.clone(), root.clone())];
        while let Some((from, to)) = stack.pop() {
            fs::create_dir_all(&to).unwrap();
            for entry in fs::read_dir(&from).unwrap().flatten() {
                let (source, target) = (entry.path(), to.join(entry.file_name()));
                if source.is_dir() {
                    stack.push((source, target));
                    continue;
                }
                fs::copy(&source, &target).unwrap();
                let modified = fs::metadata(&source).unwrap().modified().unwrap();
                let copy = fs::File::options().write(true).open(&target).unwrap();
                copy.set_modified(modified).unwrap();
            }
        }
        Self { temp, root }
    }

    fn config(&self) -> PathBuf {
        config_dir(&self.root)
    }

    fn set_aside(&self) -> PathBuf {
        self.root.join(SET_ASIDE)
    }

    fn records(&self) -> Vec<HistoryRecord> {
        let text = fs::read_to_string(self.config().join("history.jsonl")).unwrap();
        crate::history::parse_file(&text).unwrap()
    }

    fn use_2(&self) {
        let config = self.config();
        let mut settings =
            Config::parse(&fs::read_to_string(config.join("config.toml")).unwrap()).unwrap();
        settings.history.max_entries = 77;
        write_at(
            &config.join("config.toml"),
            &settings.to_toml().unwrap(),
            USED_SECS,
        );
        write_at(
            &config.join("session.json"),
            &crate::session::encode(&preview_session()).unwrap(),
            USED_SECS - 60,
        );
        let mut records = self.records();
        let play = record(&records[1], "tidal:20", NOW_SECS as i64 + 100, 5_000);
        records.push(play);
        write_at(
            &config.join("history.jsonl"),
            &crate::history::encode_file(&records).unwrap(),
            USED_SECS - 60,
        );
        let databases = databases();
        write_bytes(&config.join("library.db"), &databases.library);
        set_mtime(&config.join("library.db"), USED_SECS - 60);
        write_bytes(&self.root.join("local.db"), &databases.local);
        for (name, bytes) in &databases.set_files {
            write_bytes(
                &self
                    .root
                    .join("backups")
                    .join(&databases.set_name)
                    .join(name),
                bytes,
            );
        }
        write(&config.join("remote.json"), V2_REMOTE);
        write(&config.join("updates.json"), V2_UPDATES);
        write(&config.join("tidal_formats.jsonl"), FORMATS);
        write(
            &config.join("cast_devices.json"),
            r#"{"version":1,"devices":[]}"#,
        );
        write(&config.join("cast.json"), r#"{"version":1}"#);
        write(&config.join("tidal_session.json"), r#"{"userId":2}"#);
    }

    /// 1.2.1's going back, as its window's button runs it.
    fn go_back(&self, choice: Choice) {
        let folder = going_back::apply(&self.root, &self.config(), choice, at(BACK_SECS)).unwrap();
        assert_eq!(folder, self.set_aside());
    }

    /// One play and a phone in 1.x; the queue is still the one put back.
    fn use_1x(&self) {
        let config = self.config();
        let mut records = self.records();
        let play = record(&records[1], "tidal:30", BACK_SECS as i64 + 50, 2_000);
        records.push(play);
        write_at(
            &config.join("history.jsonl"),
            &crate::history::encode_file(&records).unwrap(),
            ONE_SECS,
        );
        write_at(&config.join("remote.json"), V1_REMOTE, ONE_SECS);
        write_at(
            &config.join("tidal_session.json"),
            r#"{"countryCode":"US","userId":3}"#,
            ONE_SECS,
        );
    }

    fn run(&self) -> Result<Option<MigrationReport>, MigrationError> {
        self.run_with(&super::super::super::no_hook)
    }

    fn run_with(&self, hook: Hook<'_>) -> Result<Option<MigrationReport>, MigrationError> {
        run_with(&self.root, None, at(RETURN_SECS), hook)
    }

    fn plays(&self) -> Vec<(String, i64)> {
        self.records()
            .iter()
            .map(|r| (r.track_id.to_string(), r.started_at))
            .collect()
    }
}

/// `normalized`, with the marker's set-aside folder by its name too, and without
/// the times in the 1.x backups' manifests: a file going back copied into place
/// has the time of the copying, which is this test's clock.
fn judged(root: &Path) -> BTreeMap<String, serde_json::Value> {
    let mut files = normalized(root);
    for (path, value) in &mut files {
        if path.starts_with(BACKUP_PREFIX) && path.ends_with(MANIFEST_FILE) {
            for entry in value.as_array_mut().unwrap() {
                entry.as_object_mut().unwrap().remove("mtime");
            }
        } else if path.starts_with(SET_ASIDE) && path.ends_with(MARKER_FILE) {
            // The conversion's own marker names this test's folder.
            let backup = value["backup_dir"].as_str().unwrap();
            let name = Path::new(backup).file_name().unwrap().to_string_lossy();
            value["backup_dir"] = name.into_owned().into();
        }
    }
    if let Some(marker) = files.get_mut(MARKER_FILE) {
        assert!(marker["set_aside"].as_str().unwrap().ends_with(SET_ASIDE));
        marker["set_aside"] = SET_ASIDE.into();
    }
    files
}

/// Two judged roots are the same; a difference names its files.
fn assert_same(
    found: &BTreeMap<String, serde_json::Value>,
    expected: &BTreeMap<String, serde_json::Value>,
    when: &str,
) {
    let paths: std::collections::BTreeSet<&String> = found.keys().chain(expected.keys()).collect();
    let differing: Vec<String> = paths
        .into_iter()
        .filter(|path| found.get(*path) != expected.get(*path))
        .map(|path| {
            format!(
                "{path}\n   found {:?}\n   expected {:?}",
                found.get(path).map(ToString::to_string),
                expected.get(path).map(ToString::to_string)
            )
        })
        .collect();
    assert!(differing.is_empty(), "{when}:\n{}", differing.join("\n"));
}

/// `check` for every index below `count`, on a few threads: most of each is
/// waiting for the disk.
fn for_each_index(count: usize, check: impl Fn(usize) + Sync) {
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, Ordering::SeqCst);
                if index >= count {
                    break;
                }
                check(index);
            });
        }
    });
}

#[test]
fn the_data_1x_set_aside_is_taken_back_end_to_end() {
    let trip = RoundTrip::new("back-full");
    let (root, config) = (&trip.root, trip.config());
    let kept_config = config_dir(&trip.set_aside());
    let before = snapshot(root);
    let folder_before = snapshot(&trip.set_aside());

    let report = trip.run().unwrap().unwrap();

    let marker = &report.marker;
    assert_eq!(marker_of(root), *marker);
    assert_eq!(marker.outcome, Outcome::TakenBack);
    assert_eq!(marker.since, Some(rfc3339_utc(at(USED_SECS))));
    assert_eq!(marker.plays_added, 1);
    assert_eq!(
        marker.set_aside,
        Some(trip.set_aside().display().to_string())
    );
    assert_eq!(marker.preview_root, None);
    assert!(marker.skipped.is_empty(), "{:?}", marker.skipped);
    let notice = notice_for(None, Some(root)).unwrap();
    assert_eq!(notice.outcome, NoticeOutcome::TakenBack);
    assert_eq!(notice.since, marker.since);
    assert_eq!(notice.plays_added, 1);

    // The 1.x data was backed up first, without the folder beside it.
    let backup = root.join(RETURN_BACKUP);
    assert_eq!(marker.backup_dir, Some(backup.display().to_string()));
    assert_eq!(
        fs::read(backup.join("history.jsonl")).unwrap(),
        before[&shown(root, "history.jsonl")]
    );
    assert!(snapshot(&backup)
        .keys()
        .all(|path| !path.contains("set-aside")));
    assert_eq!(backups(root).len(), 2, "the conversion's backup is kept");

    // 2.0's, byte for byte: settings, phones, update bookkeeping, formats.
    for name in [
        "config.toml",
        "remote.json",
        "updates.json",
        "tidal_formats.jsonl",
        "cast_devices.json",
    ] {
        assert_eq!(
            fs::read(config.join(name)).unwrap(),
            fs::read(kept_config.join(name)).unwrap(),
            "{name}"
        );
    }
    // Its queue too: 1.x's file is newer, but only a copy of the old one.
    assert_eq!(session_position(&config.join("session.json")), 777);
    // Its plays, plus the one made in 1.x since.
    assert_eq!(
        trip.plays(),
        [
            ("tidal:12".to_string(), 1),
            ("tidal:13".to_string(), 2),
            ("tidal:20".to_string(), NOW_SECS as i64 + 100),
            ("tidal:30".to_string(), BACK_SECS as i64 + 50),
        ]
    );
    assert_eq!(
        favorites(&config.join("library.db")),
        ["local:aaaa", "tidal:42"]
    );
    assert_eq!(
        db_rows(&root.join("local.db"))["artists"],
        serde_json::json!(["local:artist-1|Artist One"])
    );
    crate::library::check_set_folder(&root.join("backups").join(&databases().set_name)).unwrap();
    // The sign-in is the one 1.x used last; a cast from back then is over.
    assert_eq!(json_of(&config.join("tidal_session.json"))["userId"], 3);
    assert!(!config.join("cast.json").exists());

    // The folder is kept, untouched, and nothing of the run is left.
    assert_eq!(snapshot(&trip.set_aside()), folder_before);
    for path in snapshot(root).keys() {
        assert!(!path.starts_with(JOURNAL_DIR), "left the journal: {path}");
        assert!(!path.ends_with(TMP_SUFFIX), "left a temp file: {path}");
        assert!(!path.contains(".replaced-"), "moved aside: {path}");
    }

    // Done: the folder is there on the next start too, and is left alone.
    let done = snapshot(root);
    assert_eq!(trip.run().unwrap(), None);
    assert_eq!(snapshot(root), done);
}

/// M7-D4 on the way back: a queue 1.x really saved wins, an empty one does not.
#[test]
fn a_queue_saved_in_1x_wins_unless_it_is_empty() {
    for (empty, expected) in [(false, 888), (true, 777)] {
        let trip = RoundTrip::new("back-queue");
        let mut session = preview_session();
        session.position_ms = 888;
        if empty {
            session.queue.clear();
            session.current_index = None;
        }
        write_at(
            &trip.config().join("session.json"),
            &crate::session::encode(&session).unwrap(),
            ONE_SECS,
        );
        trip.run().unwrap().unwrap();
        let taken = session_position(&trip.config().join("session.json"));
        assert_eq!(taken, expected, "empty: {empty}");
    }
}

/// Plays from before the conversion are not 1.x's news: 2.0 had them, and when
/// its history was cleared there they stay gone.
#[test]
fn a_history_cleared_in_2_does_not_come_back_from_the_old_copy() {
    let trip = RoundTrip::new("back-cleared");
    fs::remove_file(config_dir(&trip.set_aside()).join("history.jsonl")).unwrap();
    let report = trip.run().unwrap().unwrap();
    assert_eq!(report.marker.plays_added, 1);
    assert_eq!(
        trip.plays(),
        [("tidal:30".to_string(), BACK_SECS as i64 + 50)]
    );
}

/// Start fresh, then 2.0 again before 1.x was used: there is no 1.x data to
/// back up, and 2.0's comes back whole.
#[test]
fn a_fresh_start_that_was_never_used_needs_no_backup() {
    let trip = RoundTrip::on_2("back-fresh");
    trip.go_back(Choice::StartFresh);
    let report = trip.run().unwrap().unwrap();
    assert_eq!(report.marker.outcome, Outcome::TakenBack);
    assert_eq!(report.marker.backup_dir, None);
    assert_eq!(report.marker.plays_added, 0);
    assert_eq!(trip.plays().len(), 3);
    assert_eq!(
        fs::read_to_string(trip.config().join("updates.json")).unwrap(),
        V2_UPDATES
    );
}

/// 2.0's own data comes before the preview's, which 2.0 had adopted already.
#[test]
fn the_set_aside_data_comes_before_the_preview() {
    let trip = RoundTrip::new("back-preview");
    let preview = trip.temp.path().join("OxiTide Preview");
    fill_preview(&preview);
    let preview_before = snapshot(&preview);
    let report = run_if_needed(&trip.root, Some(&preview), at(RETURN_SECS))
        .unwrap()
        .unwrap();
    assert_eq!(report.marker.outcome, Outcome::TakenBack);
    assert_eq!(snapshot(&preview), preview_before);
}

/// The newest by when the data was converted; the names' numbers repeat.
#[test]
fn the_newest_set_aside_folder_is_the_one_taken() {
    let temp = Temp::new("back-newest");
    let folder = |name: &str, converted: Option<&str>| {
        let path = temp.path().join(name);
        write(&config_dir(&path).join("config.toml"), "");
        if let Some(at) = converted {
            // An outcome only a later version knows does not hide the time.
            write(
                &path.join(MARKER_FILE),
                &serde_json::json!({ "outcome": "later", "at": at }).to_string(),
            );
        }
        path
    };
    let newest = || {
        let donor = Donor::newest_set_aside(temp.path()).unwrap()?;
        Some((donor.root, donor.since_secs))
    };
    assert_eq!(newest(), None);
    // Not folders of 2.0 data: unfinished, empty, a file, another name.
    folder("v2-set-aside-2026-12-09.partial", None);
    fs::create_dir_all(temp.path().join("v2-set-aside-2026-12-08")).unwrap();
    write(&temp.path().join("v2-set-aside-2026-12-07"), "a file");
    folder("v2-set-aside-notes", None);
    assert_eq!(newest(), None);

    // Without a marker, the day in the name.
    let unmarked = folder("v2-set-aside-2026-11-12", None);
    assert_eq!(newest(), Some((unmarked, IMPORTED_SECS)));
    folder("v2-set-aside-2026-12-01-2", Some("2026-11-29T10:00:00Z"));
    // Went back again on the same day, after the first folder was deleted.
    let later = folder("v2-set-aside-2026-12-01", Some("2026-12-01T09:00:00Z"));
    let (found, since) = newest().unwrap();
    assert_eq!(found, later);
    assert_eq!(Some(since), parse_rfc3339_utc("2026-12-01T09:00:00Z"));
}

/// 1.2.1 stopped anywhere in its going back, and 2.0 starts next: it ends where
/// a going back that finished does, with nothing of the data lost.
#[test]
fn a_going_back_that_did_not_finish_is_finished_first() {
    let base = RoundTrip::on_2("back-half-base");
    let stop_after = |trip: &RoundTrip, steps: usize| {
        going_back::apply_stopping_after(
            &trip.root,
            &trip.config(),
            Choice::PutBack,
            at(BACK_SECS),
            steps,
        )
    };
    let expected = {
        let trip = base.copy("back-half-reference");
        trip.go_back(Choice::PutBack);
        trip.run().unwrap().unwrap();
        judged(&trip.root)
    };
    // Every move and copy is a step. More steps than there are finish the run.
    const STEPS: usize = 45;
    let finished = AtomicUsize::new(0);
    for_each_index(STEPS, |steps| {
        let trip = base.copy("back-half");
        if stop_after(&trip, steps).is_ok() {
            finished.fetch_add(1, Ordering::SeqCst);
        }
        let report = trip.run().unwrap().unwrap();
        assert_eq!(report.marker.outcome, Outcome::TakenBack, "{steps} steps");
        let when = format!("stopped after {steps} steps");
        assert_same(&judged(&trip.root), &expected, &when);
    });
    let finished = finished.into_inner();
    assert!(finished > 0, "{STEPS} steps do not cover the whole run");
    assert!(finished < STEPS - 20, "only {} stops", STEPS - finished);
}

/// The crash rule of the preview's adoption holds here too.
#[test]
fn a_crash_after_any_step_takes_the_same_data_back() {
    let base = RoundTrip::new("back-crash-base");
    let (steps, expected) = {
        let trip = base.copy("back-steps");
        let seen = Mutex::new(Vec::new());
        let hook = |step: &Step| {
            seen.lock().unwrap().push(step.clone());
            Ok(())
        };
        trip.run_with(&hook).unwrap().unwrap();
        (seen.into_inner().unwrap(), judged(&trip.root))
    };
    let committed = steps
        .iter()
        .position(|step| *step == Step::Committed)
        .expect("a commit");
    for_each_index(steps.len(), |index| {
        let step = &steps[index];
        let trip = base.copy("back-crash");
        let root_before = snapshot(&trip.root);
        let passed = AtomicUsize::new(0);
        let hook = |_: &Step| {
            if passed.fetch_add(1, Ordering::SeqCst) == index {
                std::panic::resume_unwind(Box::new("injected crash"));
            }
            Ok(())
        };
        let crashed =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| trip.run_with(&hook)));
        assert!(crashed.is_err(), "no crash at {step:?}");
        assert!(!trip.root.join(MARKER_FILE).exists(), "{step:?}");
        if index < committed {
            let mut after = without_run_files(snapshot(&trip.root));
            after.retain(|path, _| !path.starts_with(JOURNAL_DIR));
            assert_eq!(after, without_run_files(root_before), "{step:?}");
        }
        trip.run().unwrap().unwrap();
        let when = format!("after a crash at {step:?}");
        assert_same(&judged(&trip.root), &expected, &when);
    });
}

/// A failure while applying leaves 1.x's data as it was, and the next start
/// takes 2.0's back.
#[test]
fn a_failure_while_taking_it_back_is_undone() {
    let trip = RoundTrip::new("back-fails");
    let before = without_run_files(snapshot(&trip.root));
    let history = shown(&trip.root, "history.jsonl");
    let hook = |step: &Step| match step {
        Step::Applied(file) if *file == history => Err(io_error("disk full")),
        _ => Ok(()),
    };
    let error = trip.run_with(&hook).unwrap_err();
    assert!(error.message.contains("undone"), "{error}");
    assert_eq!(without_run_files(snapshot(&trip.root)), before);
    assert_eq!(trip.run().unwrap().unwrap().marker.plays_added, 1);
}

/// 2.0 did not close its library before 1.2.1 moved it: the last writes are in
/// the `-wal`. They come back, and the folder's files are not touched.
#[test]
fn writes_left_in_a_wal_come_back() {
    let trip = RoundTrip::new("back-wal");
    let library = config_dir(&trip.set_aside()).join("library.db");
    let scratch = trip.temp.path().join("open.db");
    write_bytes(&scratch, &databases().library);
    {
        let connection = rusqlite::Connection::open(&scratch).unwrap();
        connection
            .pragma_update(None, "journal_mode", "WAL")
            .unwrap();
        connection
            .pragma_update(None, "wal_autocheckpoint", 0)
            .unwrap();
        connection
            .execute("DELETE FROM favorites WHERE ref = 'tidal:42'", [])
            .unwrap();
        // The files as a process that stopped leaves them.
        write_bytes(&library, &fs::read(&scratch).unwrap());
        write_bytes(
            &sidecar(&library, "-wal"),
            &fs::read(sidecar(&scratch, "-wal")).unwrap(),
        );
    }
    let folder_before = snapshot(&trip.set_aside());
    let report = trip.run().unwrap().unwrap();
    assert!(
        report.marker.skipped.is_empty(),
        "{:?}",
        report.marker.skipped
    );
    let placed = trip.config().join("library.db");
    assert_eq!(favorites(&placed), ["local:aaaa"]);
    assert!(!sidecar(&placed, "-wal").exists());
    assert_eq!(snapshot(&trip.set_aside()), folder_before);
}

/// A damaged library is listed; its backup sets come over, and the library
/// restores itself from them when it opens.
#[test]
fn a_damaged_set_aside_library_is_left_out_and_listed() {
    let trip = RoundTrip::new("back-damaged");
    let library = config_dir(&trip.set_aside()).join("library.db");
    write_bytes(&library, &[7_u8; 4096]);
    let report = trip.run().unwrap().unwrap();
    assert_eq!(
        report.marker.skipped,
        vec![SkippedFile {
            file: relative(&trip.root, &library),
            reason: DAMAGED.into()
        }]
    );
    assert!(!trip.config().join("library.db").exists());
    assert!(trip
        .root
        .join("backups")
        .join(&databases().set_name)
        .exists());
}

/// On Linux the data root is the config folder, so the 1.x backup must leave
/// out the folder beside it (and going back's journal), or it would hold a
/// second copy of 2.0's data.
#[test]
fn the_1x_backup_leaves_the_set_aside_folder_out() {
    use super::super::super::excluded;
    assert!(excluded(&[SET_ASIDE], true));
    assert!(excluded(&["v2-set-aside-2026-12-01.partial"], true));
    assert!(excluded(&["going-back.json"], false));
    assert!(!excluded(&["cache", SET_ASIDE], true));
}
