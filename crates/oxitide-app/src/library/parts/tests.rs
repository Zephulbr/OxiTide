use std::sync::Arc;
use std::time::Duration;

use oxitide_core::{ArtRef, TrackRef};

use super::super::admin::{
    back_up_now, backups, delete_plan, delete_set, restore_on_thread, restore_parts_on_thread,
    restore_plan, take_delete_set, Origin, Relaunch,
};
use super::super::backup::{self, Lock, Reason};
use super::super::testing::{day, replace_library_with_a_newer_file, Scratch};
use super::super::{open, Layout, LibraryStatus};
use super::*;
use crate::history::HistoryStore;
use crate::session::SessionItem;
use crate::state::AppState;

struct NoRestart(std::sync::atomic::AtomicUsize);

impl NoRestart {
    fn new() -> Self {
        Self(std::sync::atomic::AtomicUsize::new(0))
    }
    fn count(&self) -> usize {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl Relaunch for NoRestart {
    fn relaunch(&self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

fn play(id: u64, at: i64) -> HistoryRecord {
    HistoryRecord {
        track_id: TrackRef::tidal(id),
        title: format!("Track {id}"),
        artist: "Artist".into(),
        album: "Album".into(),
        duration_secs: 200,
        cover: None,
        started_at: at,
        listened_ms: 200_000,
        completed: true,
        artist_refs: Vec::new(),
        album_id: None,
    }
}

fn queue(ids: &[u64]) -> Session {
    Session {
        queue: ids
            .iter()
            .map(|id| {
                SessionItem::from(&oxitide_audio::queue::QueueItem {
                    track_id: TrackRef::tidal(*id),
                    title: format!("Track {id}"),
                    artist: "Artist".into(),
                    album: "Album".into(),
                    duration_secs: 200,
                    cover: None,
                    artist_refs: Vec::new(),
                    album_id: None,
                    autoplay: false,
                    ordinal: None,
                })
            })
            .collect(),
        current_index: (!ids.is_empty()).then_some(0),
        ..Session::default()
    }
}

/// The app's data in a temporary folder, with a running history and an open library.
struct App {
    scratch: Scratch,
    layout: Layout,
    state: AppState,
}

impl App {
    fn new(tag: &str) -> Self {
        let scratch = Scratch::new(tag);
        let layout = scratch.layout();
        let state = AppState::default();
        state.set_library(LibraryStatus::Open(Arc::new(
            open(&layout, day(0)).expect("open"),
        )));
        state.set_history(Arc::new(HistoryStore::start(
            scratch.config().join("history.jsonl"),
            100,
            true,
        )));
        let app = Self {
            scratch,
            layout,
            state,
        };
        app.set_config(Config::default());
        app
    }

    fn set_config(&self, config: Config) {
        config
            .save_to(&self.scratch.config().join("config.toml"))
            .expect("config");
        self.state.set_config(config);
    }

    fn set_queue(&self, ids: &[u64]) {
        crate::session::save(&self.scratch.config().join("session.json"), &queue(ids))
            .expect("session");
    }

    fn sql(&self, sql: &'static str) {
        self.state
            .library()
            .expect("open")
            .write(move |connection| connection.execute_batch(sql))
            .expect("sql");
    }

    fn playlist(&self, id: &str, name: &str, tracks: &[u64]) {
        let (id, name) = (id.to_owned(), name.to_owned());
        let tracks = tracks.to_vec();
        self.state
            .library()
            .expect("open")
            .write(move |connection| {
                connection.execute(
                    "INSERT INTO playlists (id, name, created_at, updated_at) VALUES (?1, ?2, 1, 1)",
                    [&id, &name],
                )?;
                for (position, track) in tracks.iter().enumerate() {
                    connection.execute(
                        "INSERT INTO playlist_entries VALUES (?1, ?2, ?3, '{}', 1)",
                        params![id, i64::try_from(position).unwrap(), format!("tidal:{track}")],
                    )?;
                }
                Ok(())
            })
            .expect("playlist");
    }

    fn set(&self, reason: Reason, when: u64) -> Origin {
        // Both are written by their own threads; the log answers once it is on disk.
        self.state.history().expect("history").all();
        Origin::Set(
            backup::take_set(&self.layout, reason, day(when))
                .expect("a set")
                .name,
        )
    }

    fn plan(&self, origin: &Origin) -> RestorePlanDto {
        restore_plan(&self.state, &self.layout, Some(self.scratch.root()), origin).expect("a plan")
    }

    fn restore(
        &self,
        origin: &Origin,
        choice: &Choice,
        when: u64,
        restart: &NoRestart,
    ) -> Result<super::super::admin::PartsReport, String> {
        restore_parts_on_thread(
            &self.state,
            &self.layout,
            Some(self.scratch.root()),
            origin,
            choice,
            day(when),
            restart,
        )
    }

    fn contents(&self) -> Contents {
        self.state
            .library()
            .expect("open")
            .read_blocking(read_contents)
            .expect("contents")
    }

    fn live_names(&self) -> Vec<String> {
        self.contents().live().map(|p| p.name.clone()).collect()
    }
}

fn name_of(origin: &Origin) -> &str {
    match origin {
        Origin::Set(name) | Origin::Earlier(name) => name,
    }
}

const ROAD_TRIP: &str = "oxitide:11111111-1111-4111-8111-111111111111";
const GYM: &str = "oxitide:22222222-2222-4222-8222-222222222222";
const FOCUS: &str = "oxitide:33333333-3333-4333-8333-333333333333";

#[test]
fn a_backup_of_now_differs_in_nothing() {
    let app = App::new("parts-same");
    app.playlist(ROAD_TRIP, "Road trip", &[1, 2]);
    app.set_queue(&[1, 2]);
    app.state
        .history()
        .unwrap()
        .merge(vec![play(1, 10)])
        .unwrap();
    let set = app.set(Reason::Daily, 0);

    let plan = app.plan(&set);
    assert_eq!(plan.library, LibraryPart::Same);
    assert_eq!(plan.history, HistoryPart::Same);
    assert_eq!(plan.queue, QueuePart::Same);
    assert_eq!(plan.settings, SettingsPart::Same);
    assert_eq!(plan.sources, SourcesPart::Same);
    assert_eq!(
        plan.rollback, None,
        "putting everything back changes nothing"
    );
}

#[test]
fn each_part_says_what_bringing_it_back_does() {
    let app = App::new("parts-differ");
    app.playlist(ROAD_TRIP, "Road trip", &[1, 2]);
    app.playlist(FOCUS, "Focus", &[5]);
    app.sql("INSERT INTO favorites VALUES ('track', 'local:aaaa', 1, NULL)");
    app.set_queue(&[1, 2, 3]);
    let history = app.state.history().unwrap();
    history.merge(vec![play(1, 10), play(2, 20)]).unwrap();
    let set = app.set(Reason::Daily, 0);

    app.sql("DELETE FROM playlist_entries WHERE playlist_id LIKE '%1111'");
    app.sql("DELETE FROM playlists WHERE id LIKE '%1111'");
    app.sql("DELETE FROM favorites");
    app.sql("UPDATE playlists SET name = 'Deep focus' WHERE id LIKE '%3333'");
    app.playlist(GYM, "Gym", &[9]);
    app.set_queue(&[7]);
    history.clear();
    history.merge(vec![play(3, 30)]).unwrap();
    let mut config = Config::default();
    config.ui.zoom = 120;
    config.history.max_entries = 100;
    config.ui.window_width = 777;
    config.sources.disabled = vec!["tidal".into()];
    app.set_config(config);

    let plan = app.plan(&set);
    assert_eq!(
        plan.library,
        LibraryPart::Differs {
            playlists: vec![MissingPlaylist {
                id: ROAD_TRIP.into(),
                name: "Road trip".into(),
                count: 2
            }],
            favorites: 1
        }
    );
    assert_eq!(plan.history, HistoryPart::Differs { plays: 2 });
    assert_eq!(plan.queue, QueuePart::Differs { now: 1, then: 3 });
    assert_eq!(
        plan.settings,
        SettingsPart::Differs { count: 2 },
        "the zoom and the history limit; the window's size is not a setting"
    );
    assert_eq!(
        plan.sources,
        SourcesPart::Differs {
            now: 0,
            then: 0,
            folders: false
        }
    );
    assert_eq!(
        plan.rollback,
        Some(RollbackDto {
            playlists_added: vec!["Gym".into()],
            playlists_changed: vec!["Deep focus".into()],
            playlists_back: vec!["Road trip".into()],
            favorites_added: 0,
            favorites_back: 1,
            plays_added: 1,
            plays_back: 2,
            queue: Some((1, 3)),
            settings: 2,
            sources: true,
            library_closed: false,
        })
    );
}

#[test]
fn collections_only_gain_and_nothing_restarts() {
    let app = App::new("parts-add");
    app.playlist(ROAD_TRIP, "Road trip", &[1, 2]);
    app.playlist(FOCUS, "Focus", &[5]);
    app.sql("INSERT INTO favorites VALUES ('track', 'local:aaaa', 1, NULL)");
    let history = app.state.history().unwrap();
    history.merge(vec![play(1, 10), play(2, 20)]).unwrap();
    let set = app.set(Reason::Daily, 0);
    app.sql("DELETE FROM playlist_entries; DELETE FROM playlists; DELETE FROM favorites;");
    app.playlist(GYM, "Gym", &[9]);
    history.clear();
    history.merge(vec![play(3, 15)]).unwrap();

    let restart = NoRestart::new();
    let choice = Choice {
        playlists: vec![ROAD_TRIP.into()],
        favorites: true,
        history: true,
        ..Choice::default()
    };
    let report = app.restore(&set, &choice, 1, &restart).expect("restored");
    assert_eq!(report.playlists, [ROAD_TRIP]);
    assert_eq!(report.favorites, [("track".into(), "local:aaaa".into())]);
    assert_eq!(report.plays, 2);
    assert_eq!(restart.count(), 0, "adding needs no restart");
    assert_eq!(
        app.live_names(),
        ["Road trip", "Gym"],
        "Focus was not picked"
    );
    let starts: Vec<i64> = history.all().iter().map(|r| r.started_at).collect();
    assert_eq!(starts, [20, 15, 10], "each play at its place in time");
    let road_trip = &app.contents().playlists[0];
    assert_eq!(road_trip.count(), 2, "with its tracks");

    assert_eq!(
        backups(&app.layout).sets[0].reason.as_deref(),
        Some("restore"),
        "the data as it was is backed up first"
    );
    let again = app.restore(&set, &choice, 2, &restart).expect("again");
    assert_eq!(
        again,
        super::super::admin::PartsReport::default(),
        "nothing twice"
    );
}

#[test]
fn the_single_parts_replace_their_own_files_and_restart_once() {
    let app = App::new("parts-replace");
    let mut then = Config::default();
    then.ui.zoom = 90;
    then.sources.disabled = vec!["tidal".into()];
    app.set_config(then);
    app.set_queue(&[1, 2]);
    let set = app.set(Reason::Daily, 0);
    let mut now = Config::default();
    now.ui.zoom = 130;
    now.ui.window_width = 900;
    app.set_config(now);
    app.set_queue(&[7]);

    let restart = NoRestart::new();
    let settings = Choice {
        settings: true,
        ..Choice::default()
    };
    app.restore(&set, &settings, 1, &restart).expect("settings");
    let on_disk = Config::load_from(&app.scratch.config().join("config.toml"));
    assert_eq!(on_disk.ui.zoom, 90, "the setting is the backup's");
    assert_eq!(on_disk.ui.window_width, 900, "the window stays");
    assert!(
        on_disk.sources.disabled.is_empty(),
        "the sources are another part"
    );
    let session = || {
        let text = std::fs::read_to_string(app.scratch.config().join("session.json")).unwrap();
        crate::session::parse(&text).unwrap().queue.len()
    };
    assert_eq!(session(), 1, "the queue was not asked for");
    assert_eq!(restart.count(), 1);
    assert!(!app.state.restoring());

    let rest = Choice {
        queue: true,
        sources: true,
        ..Choice::default()
    };
    app.restore(&set, &rest, 2, &restart)
        .expect("queue and sources");
    assert_eq!(session(), 2);
    let on_disk = Config::load_from(&app.scratch.config().join("config.toml"));
    assert_eq!(on_disk.sources.disabled, ["tidal"]);
    assert_eq!(
        on_disk.ui.zoom, 130,
        "from the settings in use, not the file"
    );
    assert_eq!(restart.count(), 2);
}

#[test]
fn a_settings_file_older_than_a_setting_leaves_that_setting_alone() {
    let mut current = Config::default();
    current.ui.zoom = 130;
    current.connect.show_devices = !Config::default().connect.show_devices;
    let mut old = table_of(&Config::default()).expect("table");
    old.remove("connect");
    old["ui"].as_table_mut().unwrap()["zoom"] = Value::Integer(100);
    let text = toml::to_string(&old).expect("text");

    let (config, changed) = with_settings(&current, &text, true).expect("merged");
    assert_eq!(changed, 1, "only the zoom");
    assert_eq!(config.ui.zoom, 100);
    assert_eq!(config.connect, current.connect);
}

#[test]
fn an_unset_key_comes_back_unset_from_a_set_and_is_left_alone_by_1x_data() {
    let mut current = Config::default();
    current
        .shortcuts
        .insert("play".into(), vec!["Ctrl+P".into(), String::new()]);
    let text = Config::default().to_toml().expect("text");
    let (from_set, changed) = with_settings(&current, &text, true).expect("a set");
    assert!(from_set.shortcuts.is_empty());
    assert_eq!(changed, 1);
    let (from_1x, changed) = with_settings(&current, &text, false).expect("1.x");
    assert_eq!(from_1x.shortcuts, current.shortcuts);
    assert_eq!(changed, 0);
}

#[test]
fn a_full_history_says_so_instead_of_offering_plays_it_would_drop() {
    let app = App::new("parts-full");
    let history = app.state.history().unwrap();
    history
        .merge((1..=3).map(|n| play(1, n)).collect())
        .unwrap();
    let set = app.set(Reason::Daily, 0);
    history.clear();
    history
        .merge((10..=108).map(|n| play(2, n)).collect())
        .unwrap();
    assert_eq!(
        app.plan(&set).history,
        HistoryPart::Differs { plays: 1 },
        "one place left"
    );
    history.merge(vec![play(2, 200)]).unwrap();
    assert_eq!(app.plan(&set).history, HistoryPart::Full { limit: 100 });
    assert_eq!(history.merge(vec![play(1, 1)]), Ok(0), "and none is added");
    assert_eq!(history.all().len(), 100);
}

#[test]
fn a_set_from_before_a_deletion_undoes_it_and_never_makes_two() {
    let app = App::new("parts-undo");
    app.playlist(ROAD_TRIP, "Road trip", &[1, 2]);
    let subject = Subject {
        id: ROAD_TRIP.into(),
        name: "Road trip".into(),
    };
    let set = Origin::Set(take_delete_set(&app.layout, subject, day(0)).expect("the set"));
    let listed = backups(&app.layout).sets;
    assert_eq!(listed[0].subject.as_ref().unwrap().name, "Road trip");
    assert_eq!(app.plan(&set).subject.unwrap().place, Place::Here);

    // In Recently deleted, renamed before it was deleted: it comes back as it was then.
    app.sql("UPDATE playlists SET deleted_at = 5, name = 'Road trip 2'");
    let subject = app.plan(&set).subject.expect("about a playlist");
    assert_eq!(
        (
            subject.place,
            subject.name.as_str(),
            subject.count,
            subject.deleted_at
        ),
        (Place::Deleted, "Road trip 2", 2, Some(5))
    );
    let choice = Choice {
        playlists: vec![ROAD_TRIP.into()],
        ..Choice::default()
    };
    app.restore(&set, &choice, 1, &NoRestart::new())
        .expect("undone");
    assert_eq!(app.live_names(), ["Road trip 2"]);
    assert_eq!(app.contents().playlists.len(), 1);

    // Gone for good: it comes back from the backup, with the same id.
    app.sql("DELETE FROM playlist_entries; DELETE FROM playlists;");
    assert_eq!(app.plan(&set).subject.unwrap().place, Place::Gone);
    app.restore(&set, &choice, 2, &NoRestart::new())
        .expect("brought back");
    let contents = app.contents();
    assert_eq!(contents.playlists[0].id, ROAD_TRIP);
    assert_eq!(contents.playlists[0].count(), 2);
}

#[test]
fn delete_says_what_is_lost_and_where_the_rest_is() {
    let app = App::new("parts-delete");
    app.playlist(ROAD_TRIP, "Road trip", &[1]);
    let older = app.set(Reason::Daily, 0);
    let subject = Subject {
        id: ROAD_TRIP.into(),
        name: "Road trip".into(),
    };
    let set = Origin::Set(take_delete_set(&app.layout, subject, day(1)).expect("the set"));
    app.sql("UPDATE playlists SET deleted_at = 5");
    let newest = app.set(Reason::Daily, 2);

    let plan = |set: &Origin| delete_plan(&app.state, &app.layout, name_of(set)).expect("plan");
    let told = plan(&set).subject.expect("the playlist");
    assert_eq!((told.here, told.other_backups), (false, 1));
    assert_eq!(told.until, Some(playlists::kept_until(5)));
    assert!(plan(&set).last_copies.is_empty());

    app.sql("DELETE FROM playlist_entries; DELETE FROM playlists;");
    assert!(plan(&set).last_copies.is_empty(), "the older set has it");
    delete_set(&app.layout, name_of(&older)).expect("an unlocked set");
    assert_eq!(plan(&set).last_copies.len(), 1, "now it is the last copy");
    let error = delete_set(&app.layout, name_of(&newest)).expect_err("locked");
    assert!(error.contains("newest"), "{error}");
}

#[test]
fn locks_follow_the_newest_set_that_restores_or_the_problem() {
    let app = App::new("parts-locks");
    app.playlist(ROAD_TRIP, "Road trip", &[1]);
    let first = app.set(Reason::Daily, 0);
    let second = app.set(Reason::Daily, 1);
    let damaged = app.set(Reason::Daily, 2);
    std::fs::write(
        app.layout
            .backups
            .join(name_of(&damaged))
            .join("library.db"),
        b"broken",
    )
    .unwrap();
    std::fs::create_dir_all(app.layout.backups.join("my-notes")).unwrap();
    let locks = || -> Vec<(String, Option<Lock>)> {
        backups(&app.layout)
            .sets
            .into_iter()
            .map(|set| (set.name, set.lock))
            .collect()
    };
    assert_eq!(
        locks(),
        [
            (name_of(&damaged).to_owned(), None),
            (name_of(&second).to_owned(), Some(Lock::Newest)),
            (name_of(&first).to_owned(), None),
            ("my-notes".to_owned(), Some(Lock::Foreign)),
        ]
    );
    assert!(delete_set(&app.layout, "my-notes").is_err());

    std::fs::write(
        app.layout.marker(),
        format!(
            r#"{{"version":1,"since":"{}","kind":"lost","reason":"x","moved_to":null}}"#,
            backup::rfc3339(day(1))
        ),
    )
    .unwrap();
    let now = backups(&app.layout);
    let problem = now.problem.expect("a problem stands");
    assert_eq!(problem.restore_from.as_deref(), Some(name_of(&first)));
    assert_eq!(problem.since, Some(backup::rfc3339(day(1))));
    let shown: Vec<(Option<Lock>, bool)> = now
        .sets
        .iter()
        .take(3)
        .map(|set| (set.lock, set.after_problem))
        .collect();
    assert_eq!(
        shown,
        [(None, true), (None, true), (Some(Lock::Problem), false)],
        "only the set from before it is locked"
    );
}

#[test]
fn a_problem_is_over_once_everything_from_before_it_is_back() {
    let app = App::new("parts-problem");
    app.playlist(ROAD_TRIP, "Road trip", &[1]);
    app.playlist(GYM, "Gym", &[2]);
    let set = app.set(Reason::Daily, 0);
    drop(app.state.take_library().unwrap());
    replace_library_with_a_newer_file(&app.layout);
    app.state.set_library(LibraryStatus::Open(Arc::new(
        open(&app.layout, day(1)).expect("the empty start"),
    )));
    assert!(app.layout.marker().exists());

    let part = Choice {
        playlists: vec![GYM.into()],
        favorites: true,
        ..Choice::default()
    };
    let report = app.restore(&set, &part, 2, &NoRestart::new()).expect("one");
    assert!(
        !report.cleared && app.layout.marker().exists(),
        "Road trip is still lost"
    );
    let all = Choice {
        playlists: vec![GYM.into(), ROAD_TRIP.into()],
        favorites: true,
        ..Choice::default()
    };
    let report = app.restore(&set, &all, 3, &NoRestart::new()).expect("both");
    assert!(report.cleared && !app.layout.marker().exists());
}

#[test]
fn a_set_the_user_made_stays_and_is_not_counted() {
    let app = App::new("parts-manual");
    let made = back_up_now(&app.state, &app.layout, day(0)).expect("made");
    for when in 1..=6 {
        backup::take_set(&app.layout, Reason::Restore, day(when)).expect("a set");
    }
    let sets = backups(&app.layout).sets;
    let count = |reason: &str| {
        sets.iter()
            .filter(|set| set.reason.as_deref() == Some(reason))
            .count()
    };
    assert_eq!((count("manual"), count("restore")), (1, 5));
    delete_set(&app.layout, &made).expect("the user can delete it");
}

#[test]
fn a_restore_spares_the_set_it_reads() {
    let app = App::new("parts-spare");
    app.playlist(ROAD_TRIP, "Road trip", &[1]);
    let oldest = app.set(Reason::Restore, 0);
    for when in 1..5 {
        backup::take_set(&app.layout, Reason::Restore, day(when)).expect("a set");
    }
    app.sql("DELETE FROM playlist_entries; DELETE FROM playlists;");
    let choice = Choice {
        playlists: vec![ROAD_TRIP.into()],
        ..Choice::default()
    };
    app.restore(&oldest, &choice, 6, &NoRestart::new())
        .expect("restored");
    assert!(app.layout.backups.join(name_of(&oldest)).exists());
}

#[test]
fn the_1x_copy_brings_in_the_queue_and_settings_only() {
    let app = App::new("parts-1x");
    app.set_queue(&[7]);
    let name = "config.v1-backup-2026-12-02";
    let dir = app.scratch.root().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let mut old = table_of(&Config::default()).unwrap();
    old.remove("sources");
    old.remove("local");
    old["ui"].as_table_mut().unwrap()["zoom"] = Value::Integer(110);
    let files = [
        ("config.toml", toml::to_string(&old).unwrap()),
        (
            "session.json",
            crate::session::encode(&queue(&[1, 2])).unwrap(),
        ),
        (
            "history.jsonl",
            crate::history::encode_file(&[play(1, 10)]).unwrap(),
        ),
    ];
    let entries: Vec<serde_json::Value> = files
        .iter()
        .map(|(file, text)| {
            std::fs::write(dir.join(file), text).unwrap();
            serde_json::json!({"path": file, "size": text.len(), "sha256": backup::sha256_hex(text.as_bytes())})
        })
        .collect();
    let manifest = serde_json::json!({"version": 1, "created_at": "2026-12-02T10:00:00Z",
        "app_version": "2.0.0", "from": "x", "files": entries});
    std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    app.state
        .history()
        .unwrap()
        .merge(vec![play(1, 10)])
        .unwrap();

    let origin = Origin::Earlier(name.into());
    let plan = app.plan(&origin);
    assert_eq!(plan.created_at.as_deref(), Some("2026-12-02T10:00:00Z"));
    assert_eq!(plan.library, LibraryPart::Absent);
    assert_eq!(plan.sources, SourcesPart::Absent);
    assert_eq!(
        plan.history,
        HistoryPart::Same,
        "it came along with the move"
    );
    assert_eq!(plan.queue, QueuePart::Differs { now: 1, then: 2 });
    assert_eq!(plan.settings, SettingsPart::Differs { count: 1 });
    assert_eq!(plan.rollback, None);

    let choice = Choice {
        queue: true,
        settings: true,
        ..Choice::default()
    };
    let restart = NoRestart::new();
    app.restore(&origin, &choice, 1, &restart)
        .expect("brought in");
    assert_eq!(restart.count(), 1);
    let on_disk = Config::load_from(&app.scratch.config().join("config.toml"));
    assert_eq!(on_disk.ui.zoom, 110);

    std::fs::write(dir.join("session.json"), "tampered").unwrap();
    assert!(restore_plan(&app.state, &app.layout, Some(app.scratch.root()), &origin).is_err());
    let set_aside = Origin::Earlier("v2-set-aside-2026-12-19".into());
    assert!(restore_plan(
        &app.state,
        &app.layout,
        Some(app.scratch.root()),
        &set_aside
    )
    .is_err());
}

#[test]
fn a_part_a_backup_lacks_is_refused_before_anything_changes() {
    let app = App::new("parts-lacks");
    let set = app.set(Reason::Daily, 0);
    let choice = Choice {
        queue: true,
        ..Choice::default()
    };
    assert_eq!(app.plan(&set).queue, QueuePart::Absent);
    assert!(app.restore(&set, &choice, 1, &NoRestart::new()).is_err());
    assert_eq!(
        backups(&app.layout).sets.len(),
        1,
        "no set was taken either"
    );
}

#[test]
fn a_set_from_before_recently_deleted_still_reads() {
    let scratch = Scratch::new("parts-old-schema");
    let path = scratch.config().join("old.db");
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch(super::super::schema::V1)
        .expect("version 1");
    connection
        .execute_batch("INSERT INTO playlists VALUES ('oxitide:1', 'Mix', '', 1, 1)")
        .unwrap();
    let contents = read_contents(&connection).expect("reads");
    assert_eq!(contents.live().count(), 1);
    assert_eq!(backup::counts_of(&connection).unwrap().playlists, 1);
}

#[test]
fn a_whole_restore_writes_the_live_queue_into_its_own_backup_first() {
    let app = App::new("parts-whole");
    app.set_queue(&[1]);
    let set = app.set(Reason::Daily, 0);
    app.set_queue(&[5, 6]);
    let restart = NoRestart::new();
    let report = restore_on_thread(
        &app.state,
        &app.layout,
        name_of(&set),
        day(1),
        Duration::from_secs(5),
        &restart,
    )
    .expect("restored");
    let kept = app
        .layout
        .backups
        .join(report.pre_restore_set.expect("taken first"))
        .join("session.json");
    let text = std::fs::read_to_string(kept).unwrap();
    assert_eq!(crate::session::parse(&text).unwrap().queue.len(), 2);
    assert_eq!(restart.count(), 1);
}

#[test]
fn a_playlists_covers_come_from_its_first_entries() {
    let cover = "tidal:660f113b-e63f-4c2b-a021-33350ca6948b";
    let snapshot = format!(r#"{{"cover":"{cover}"}}"#);
    let arts = playlists::cover_arts(["{}", snapshot.as_str(), snapshot.as_str()].into_iter());
    assert_eq!(arts, [ArtRef::from_legacy_str(cover).unwrap()]);
}
