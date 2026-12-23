//! Restoring a backup part by part (BK-D6 to BK-D12).
//!
//! A backup is a set (`backup.rs`) or the copy of the 1.x data (`earlier.rs`). It is read
//! into five parts, and [`compare`] says for each what bringing it back would do now. It
//! changes nothing and reads no live file: the caller passes what the app holds.
//!
//! Collections (playlists, favorites, history) only ever gain what is missing. Single
//! things (queue, settings, sources) are replaced. Playlists are matched by id, so one in
//! Recently deleted is brought back from there and never twice.

use std::collections::{HashMap, HashSet};

use oxitide_core::ArtRef;
use oxitide_local::db::rusqlite::{
    self, params, Connection, OptionalExtension, TransactionBehavior,
};
use oxitide_local::volume::LibraryRoot;
use serde::{Deserialize, Serialize};
use toml::{Table, Value};

use super::backup::{self, Subject};
use super::{playlists, Error, Library};
use crate::config::Config;
use crate::history::{self, HistoryRecord};
use crate::session::Session;

// ---- What a library holds -----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Entry {
    position: i64,
    track_ref: String,
    snapshot: String,
    added_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Playlist {
    pub id: String,
    pub name: String,
    description: String,
    created_at: i64,
    updated_at: i64,
    pub deleted_at: Option<i64>,
    entries: Vec<Entry>,
}

impl Playlist {
    /// The same name, description and tracks in the same order.
    fn same_as(&self, other: &Playlist) -> bool {
        self.name == other.name
            && self.description == other.description
            && self.entries.len() == other.entries.len()
            && self
                .entries
                .iter()
                .zip(&other.entries)
                .all(|(a, b)| a.track_ref == b.track_ref)
    }

    fn count(&self) -> u32 {
        u32::try_from(self.entries.len()).unwrap_or(u32::MAX)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Favorite {
    kind: String,
    reference: String,
    added_at: i64,
    anchors: Option<String>,
}

/// The playlists and favorites of a `library.db`, live or in a set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Contents {
    pub playlists: Vec<Playlist>,
    pub favorites: Vec<Favorite>,
}

impl Contents {
    pub fn live(&self) -> impl Iterator<Item = &Playlist> {
        self.playlists
            .iter()
            .filter(|playlist| playlist.deleted_at.is_none())
    }

    fn favorite_keys(&self) -> HashSet<(&str, &str)> {
        self.favorites
            .iter()
            .map(|favorite| (favorite.kind.as_str(), favorite.reference.as_str()))
            .collect()
    }
}

/// Reads the playlists and favorites of any schema version a set can hold.
pub(super) fn read_contents(connection: &Connection) -> rusqlite::Result<Contents> {
    let deleted_at = if backup::has_deleted_at(connection)? {
        "deleted_at"
    } else {
        "NULL"
    };
    let mut entries: HashMap<String, Vec<Entry>> = HashMap::new();
    let mut statement = connection.prepare(
        "SELECT playlist_id, position, track_ref, snapshot, added_at FROM playlist_entries
         ORDER BY playlist_id, position",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        entries.entry(row.get(0)?).or_default().push(Entry {
            position: row.get(1)?,
            track_ref: row.get(2)?,
            snapshot: row.get(3)?,
            added_at: row.get(4)?,
        });
    }
    let playlists = connection
        .prepare(&format!(
            "SELECT id, name, description, created_at, updated_at, {deleted_at} FROM playlists
             ORDER BY created_at, id"
        ))?
        .query_map([], |row| {
            let id: String = row.get(0)?;
            Ok(Playlist {
                entries: entries.remove(&id).unwrap_or_default(),
                id,
                name: row.get(1)?,
                description: row.get(2)?,
                created_at: row.get(3)?,
                updated_at: row.get(4)?,
                deleted_at: row.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let favorites = connection
        .prepare("SELECT kind, ref, added_at, anchors FROM favorites ORDER BY added_at, kind, ref")?
        .query_map([], |row| {
            Ok(Favorite {
                kind: row.get(0)?,
                reference: row.get(1)?,
                added_at: row.get(2)?,
                anchors: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Contents {
        playlists,
        favorites,
    })
}

/// What [`bring_back`] changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Brought {
    pub playlists: Vec<String>,
    /// `(kind, ref)` of each favorite added.
    pub favorites: Vec<(String, String)>,
}

/// Adds the playlists `ids` and, when asked, the favorites of `from` that the library
/// lacks, in one transaction. A playlist in Recently deleted comes back from there as it
/// was deleted; one that is live already is left alone.
pub(super) fn bring_back(
    library: &Library,
    from: Contents,
    ids: HashSet<String>,
    favorites: bool,
) -> Result<Brought, Error> {
    library.write(move |connection| {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut brought = Brought::default();
        for playlist in from.live().filter(|playlist| ids.contains(&playlist.id)) {
            let deleted: Option<bool> = transaction
                .query_row(
                    "SELECT deleted_at IS NOT NULL FROM playlists WHERE id = ?1",
                    [&playlist.id],
                    |row| row.get(0),
                )
                .optional()?;
            match deleted {
                Some(false) => continue,
                Some(true) => {
                    transaction.execute(
                        "UPDATE playlists SET deleted_at = NULL WHERE id = ?1",
                        [&playlist.id],
                    )?;
                }
                None => insert(&transaction, playlist)?,
            }
            brought.playlists.push(playlist.id.clone());
        }
        if favorites {
            for favorite in &from.favorites {
                let added = transaction.execute(
                    "INSERT OR IGNORE INTO favorites (kind, ref, added_at, anchors)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![
                        favorite.kind,
                        favorite.reference,
                        favorite.added_at,
                        favorite.anchors
                    ],
                )?;
                if added > 0 {
                    brought
                        .favorites
                        .push((favorite.kind.clone(), favorite.reference.clone()));
                }
            }
        }
        transaction.commit()?;
        Ok(brought)
    })
}

fn insert(connection: &Connection, playlist: &Playlist) -> rusqlite::Result<()> {
    connection.execute(
        "INSERT INTO playlists (id, name, description, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            playlist.id,
            playlist.name,
            playlist.description,
            playlist.created_at,
            playlist.updated_at
        ],
    )?;
    let mut statement = connection.prepare_cached(
        "INSERT INTO playlist_entries (playlist_id, position, track_ref, snapshot, added_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for entry in &playlist.entries {
        statement.execute(params![
            playlist.id,
            entry.position,
            entry.track_ref,
            entry.snapshot,
            entry.added_at
        ])?;
    }
    Ok(())
}

// ---- The two sides ------------------------------------------------------------

/// One part of a backup.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Held<T> {
    /// The backup does not have it.
    Absent,
    /// It is there and does not read.
    Unreadable,
    Is(T),
}

/// A backup, read and checked.
#[derive(Debug, Clone)]
pub(super) struct Backup {
    /// RFC 3339, UTC.
    pub created_at: Option<String>,
    pub subject: Option<Subject>,
    pub library: Held<Contents>,
    /// Oldest first.
    pub history: Held<Vec<HistoryRecord>>,
    pub queue: Held<Session>,
    pub parked: Option<Session>,
    /// The text of `config.toml`, known to parse.
    pub config: Held<String>,
    /// A set can be put back whole (BK-D9). The 1.x copy cannot: 2.0 has converted it.
    pub whole: bool,
}

/// What the app holds now.
#[derive(Debug, Clone)]
pub(super) struct Current {
    /// `None` when `library.db` is not open.
    pub library: Option<Contents>,
    pub history: Vec<HistoryRecord>,
    /// The most plays the history keeps.
    pub history_cap: usize,
    pub queue: Session,
    pub config: Config,
}

// ---- The comparison -----------------------------------------------------------

/// What the restore list shows for each part (BK-D7). The UI decides the wording.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RestorePlanDto {
    /// RFC 3339, UTC.
    pub created_at: Option<String>,
    pub library: LibraryPart,
    pub history: HistoryPart,
    pub queue: QueuePart,
    pub settings: SettingsPart,
    pub sources: SourcesPart,
    /// What putting everything back would change; `None` when that would change nothing,
    /// and for the 1.x copy.
    pub rollback: Option<RollbackDto>,
    /// The playlist the set was taken before deleting (BK-D10).
    pub subject: Option<SubjectDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MissingPlaylist {
    pub id: String,
    pub name: String,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum LibraryPart {
    Absent,
    Unreadable,
    /// `library.db` is not open, so nothing can be added to it.
    Closed,
    Same,
    /// Every playlist and favorite of the backup is still there, though not all are as
    /// they were: nothing to add.
    Kept,
    Differs {
        playlists: Vec<MissingPlaylist>,
        favorites: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum HistoryPart {
    Absent,
    Unreadable,
    Same,
    /// The backup has older plays, and the log already holds as many as it may.
    Full {
        limit: u64,
    },
    Differs {
        plays: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum QueuePart {
    Absent,
    Unreadable,
    Same,
    Differs { now: u64, then: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SettingsPart {
    Absent,
    Unreadable,
    Same,
    Differs { count: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SourcesPart {
    Absent,
    Unreadable,
    Same,
    /// `folders`: the library folders themselves differ, not only the settings around them.
    Differs {
        now: u64,
        then: u64,
        folders: bool,
    },
}

/// What *Put everything back* changes, part by part (BK-D9, BK-D9a). Names are given
/// whole; the UI shortens a long list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RollbackDto {
    /// Playlists made since: they go.
    pub playlists_added: Vec<String>,
    /// Playlists in both that changed since: they go back to how they were.
    pub playlists_changed: Vec<String>,
    /// Playlists that come back.
    pub playlists_back: Vec<String>,
    pub favorites_added: u64,
    pub favorites_back: u64,
    pub plays_added: u64,
    pub plays_back: u64,
    /// The queue's tracks now and in the backup.
    pub queue: Option<(u64, u64)>,
    pub settings: u64,
    pub sources: bool,
    /// The library is not open, so what happens to the playlists is not known.
    pub library_closed: bool,
}

/// Where the playlist a set is about is now (BK-D10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// In the playlists: there is nothing to undo.
    Here,
    /// In Recently deleted: it comes back from there.
    Deleted,
    /// Only in backups.
    Gone,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SubjectDto {
    pub id: String,
    pub name: String,
    pub count: u32,
    pub covers: Vec<ArtRef>,
    pub place: Place,
    /// Unix milliseconds, UTC, while it is in Recently deleted.
    pub deleted_at: Option<i64>,
}

fn size(length: usize) -> u64 {
    u64::try_from(length).unwrap_or(u64::MAX)
}

/// What bringing back each part of `backup` would do to `current`.
pub(super) fn compare(backup: &Backup, current: &Current) -> RestorePlanDto {
    let mut rollback = RollbackDto::default();
    let library = compare_library(&backup.library, current.library.as_ref(), &mut rollback);
    let history = compare_history(&backup.history, current, &mut rollback);
    let queue = compare_queue(&backup.queue, &current.queue);
    if let QueuePart::Differs { now, then } = queue {
        rollback.queue = Some((now, then));
    }
    let (settings, sources) = compare_config(&backup.config, &current.config, backup.whole);
    if let SettingsPart::Differs { count } = settings {
        rollback.settings = count;
    }
    rollback.sources = matches!(sources, SourcesPart::Differs { .. });
    let nothing = rollback == RollbackDto::default();
    RestorePlanDto {
        created_at: backup.created_at.clone(),
        library,
        history,
        queue,
        settings,
        sources,
        rollback: (backup.whole && !nothing).then_some(rollback),
        subject: subject_of(backup, current),
    }
}

fn compare_library(
    backup: &Held<Contents>,
    current: Option<&Contents>,
    rollback: &mut RollbackDto,
) -> LibraryPart {
    let then = match backup {
        Held::Absent => return LibraryPart::Absent,
        Held::Unreadable => return LibraryPart::Unreadable,
        Held::Is(contents) => contents,
    };
    let Some(now) = current else {
        rollback.library_closed = true;
        return LibraryPart::Closed;
    };
    let live: HashMap<&str, &Playlist> = now.live().map(|p| (p.id.as_str(), p)).collect();
    let mut missing = Vec::new();
    for playlist in then.live() {
        match live.get(playlist.id.as_str()) {
            None => {
                rollback.playlists_back.push(playlist.name.clone());
                missing.push(MissingPlaylist {
                    id: playlist.id.clone(),
                    name: playlist.name.clone(),
                    count: playlist.count(),
                });
            }
            Some(mine) if !mine.same_as(playlist) => {
                rollback.playlists_changed.push(mine.name.clone());
            }
            Some(_) => {}
        }
    }
    let known: HashSet<&str> = then.live().map(|p| p.id.as_str()).collect();
    rollback.playlists_added = now
        .live()
        .filter(|playlist| !known.contains(playlist.id.as_str()))
        .map(|playlist| playlist.name.clone())
        .collect();
    let (mine, theirs) = (now.favorite_keys(), then.favorite_keys());
    rollback.favorites_added = size(mine.difference(&theirs).count());
    rollback.favorites_back = size(theirs.difference(&mine).count());
    if !missing.is_empty() || rollback.favorites_back > 0 {
        LibraryPart::Differs {
            playlists: missing,
            favorites: rollback.favorites_back,
        }
    } else if rollback.playlists_added.is_empty()
        && rollback.playlists_changed.is_empty()
        && rollback.favorites_added == 0
    {
        LibraryPart::Same
    } else {
        LibraryPart::Kept
    }
}

fn compare_history(
    backup: &Held<Vec<HistoryRecord>>,
    current: &Current,
    rollback: &mut RollbackDto,
) -> HistoryPart {
    let then = match backup {
        Held::Absent => return HistoryPart::Absent,
        Held::Unreadable => return HistoryPart::Unreadable,
        Held::Is(records) => records,
    };
    let missing = history::missing_from(&current.history, then).len();
    rollback.plays_back = size(missing);
    rollback.plays_added = size(history::missing_from(then, &current.history).len());
    if missing == 0 {
        return HistoryPart::Same;
    }
    match current.history_cap.saturating_sub(current.history.len()) {
        0 => HistoryPart::Full {
            limit: size(current.history_cap),
        },
        room => HistoryPart::Differs {
            plays: size(missing.min(room)),
        },
    }
}

/// The position inside the track is not compared: it moves whenever something plays.
fn compare_queue(backup: &Held<Session>, now: &Session) -> QueuePart {
    let then = match backup {
        Held::Absent => return QueuePart::Absent,
        Held::Unreadable => return QueuePart::Unreadable,
        Held::Is(session) => session,
    };
    let ids = |session: &Session| -> Vec<String> {
        session
            .queue
            .iter()
            .map(|item| item.track_id.as_str().to_owned())
            .collect()
    };
    if ids(then) == ids(now) && then.current_index == now.current_index {
        QueuePart::Same
    } else {
        QueuePart::Differs {
            now: size(now.queue.len()),
            then: size(then.queue.len()),
        }
    }
}

fn subject_of(backup: &Backup, current: &Current) -> Option<SubjectDto> {
    let subject = backup.subject.as_ref()?;
    let Held::Is(then) = &backup.library else {
        return None;
    };
    let mine = current
        .library
        .as_ref()?
        .playlists
        .iter()
        .find(|playlist| playlist.id == subject.id);
    let place = match mine {
        Some(playlist) if playlist.deleted_at.is_some() => Place::Deleted,
        Some(_) => Place::Here,
        None => Place::Gone,
    };
    // What comes back: the deleted playlist itself, else the backup's copy.
    let shown = match mine {
        Some(playlist) => playlist,
        None => then.live().find(|playlist| playlist.id == subject.id)?,
    };
    Some(SubjectDto {
        id: shown.id.clone(),
        name: shown.name.clone(),
        count: shown.count(),
        covers: playlists::cover_arts(shown.entries.iter().map(|entry| entry.snapshot.as_str())),
        place,
        deleted_at: shown.deleted_at.filter(|_| place == Place::Deleted),
    })
}

// ---- Settings and sources ------------------------------------------------------

/// The tables of `config.toml` that are the *Sources and library folders* part.
const SOURCE_TABLES: [&str; 2] = ["sources", "local"];
/// Keys of `[ui]` the app writes by itself: where the window is, whether onboarding is
/// done, the last search scope. They are not settings anyone would look for in a backup,
/// so they are neither counted nor put back.
const UI_STATE: [&str; 7] = [
    "window_width",
    "window_height",
    "window_x",
    "window_y",
    "window_maximized",
    "onboarded",
    "search_scope",
];

fn table_of(config: &Config) -> Result<Table, String> {
    Table::try_from(config).map_err(|error| error.to_string())
}

/// Copies `keys` of `from` over `to`, a missing one as missing, so they never differ.
fn carry(from: &Table, to: &mut Table, keys: &[&str]) {
    for key in keys {
        match from.get(*key) {
            Some(value) => to.insert((*key).to_owned(), value.clone()),
            None => to.remove(*key),
        };
    }
}

fn leaves(value: &Value) -> u64 {
    match value {
        Value::Table(table) => table.values().map(leaves).sum(),
        _ => 1,
    }
}

/// What the backup's file itself says, beside the values it reads as.
#[derive(Clone, Copy)]
struct Written<'a> {
    raw: Option<&'a Table>,
    default: Option<&'a Table>,
    /// A key of ours that the backup lacks was unset in it. False for the 1.x copy, where
    /// it may only be a key 1.x never had.
    unset_missing: bool,
}

impl<'a> Written<'a> {
    fn inside(self, key: &str) -> Self {
        let table =
            |side: Option<&'a Table>| side.and_then(|t| t.get(key)).and_then(Value::as_table);
        Self {
            raw: table(self.raw),
            default: table(self.default),
            ..self
        }
    }

    /// Whether the backup says anything about `key`. A setting newer than the backup is
    /// not in its file and reads as the default; that is no reason to reset it.
    fn says(self, key: &str, value: &Value) -> bool {
        self.raw.is_some_and(|raw| raw.contains_key(key))
            || self.default.and_then(|default| default.get(key)) != Some(value)
    }
}

/// Puts the backup's values into `now` and returns how many keys changed.
fn overlay(now: &mut Table, then: &Table, written: Written<'_>) -> u64 {
    let mut changed = 0;
    for (key, value) in then {
        if let (Some(Value::Table(mine)), Value::Table(theirs)) = (now.get_mut(key), value) {
            changed += overlay(mine, theirs, written.inside(key));
        } else if now.get(key) != Some(value) && written.says(key, value) {
            changed += leaves(value);
            now.insert(key.clone(), value.clone());
        }
    }
    if written.unset_missing {
        let gone: Vec<String> = now
            .keys()
            .filter(|key| !then.contains_key(*key))
            .cloned()
            .collect();
        for key in gone {
            changed += now.remove(&key).as_ref().map_or(0, leaves);
        }
    }
    changed
}

/// `current` with the backup's settings, and how many of them differ. The sources, the
/// library folders and [`UI_STATE`] stay as they are.
fn with_settings(current: &Config, text: &str, whole: bool) -> Result<(Config, u64), String> {
    let raw: Table = text
        .parse()
        .map_err(|_| "config.toml did not read".to_owned())?;
    let parsed = Config::parse(text).map_err(|_| "config.toml did not read".to_owned())?;
    let default = table_of(&Config::default())?;
    let mut now = table_of(current)?;
    let mut then = table_of(&parsed)?;
    carry(&now, &mut then, &SOURCE_TABLES);
    if let (Some(Value::Table(mine)), Some(Value::Table(theirs))) =
        (now.get("ui"), then.get_mut("ui"))
    {
        carry(mine, theirs, &UI_STATE);
    }
    let changed = overlay(
        &mut now,
        &then,
        Written {
            raw: Some(&raw),
            default: Some(&default),
            unset_missing: whole,
        },
    );
    let merged = toml::to_string(&now).map_err(|error| error.to_string())?;
    let config = Config::parse(&merged).map_err(|error| error.message().to_owned())?;
    Ok((config, changed))
}

/// `current` with the backup's sources and library folders; `None` when its file has
/// neither table (1.x data).
fn with_sources(current: &Config, text: &str) -> Result<Option<Config>, String> {
    let raw: Table = text
        .parse()
        .map_err(|_| "config.toml did not read".to_owned())?;
    let then = Config::parse(text).map_err(|_| "config.toml did not read".to_owned())?;
    let has = |key: &str| raw.contains_key(key);
    if !SOURCE_TABLES.into_iter().any(has) {
        return Ok(None);
    }
    let mut merged = current.clone();
    if has("sources") {
        merged.sources = then.sources;
    }
    if has("local") {
        merged.local = then.local;
    }
    Ok(Some(merged))
}

/// The folders without their labels, which only name the drive on screen.
fn folders(roots: &[LibraryRoot]) -> Vec<LibraryRoot> {
    roots
        .iter()
        .map(|root| LibraryRoot {
            label: None,
            ..root.clone()
        })
        .collect()
}

fn compare_config(
    backup: &Held<String>,
    current: &Config,
    whole: bool,
) -> (SettingsPart, SourcesPart) {
    let text = match backup {
        Held::Absent => return (SettingsPart::Absent, SourcesPart::Absent),
        Held::Unreadable => return (SettingsPart::Unreadable, SourcesPart::Unreadable),
        Held::Is(text) => text,
    };
    let settings = match with_settings(current, text, whole) {
        Err(_) => SettingsPart::Unreadable,
        Ok((_, 0)) => SettingsPart::Same,
        Ok((_, count)) => SettingsPart::Differs { count },
    };
    let sources = match with_sources(current, text) {
        Err(_) => SourcesPart::Unreadable,
        Ok(None) => SourcesPart::Absent,
        Ok(Some(then)) => {
            let (mine, theirs) = (folders(&current.local.roots), folders(&then.local.roots));
            let around = |config: &Config| {
                let mut local = config.local.clone();
                local.roots = Vec::new();
                (config.sources.clone(), local)
            };
            if mine == theirs && around(current) == around(&then) {
                SourcesPart::Same
            } else {
                SourcesPart::Differs {
                    now: size(mine.len()),
                    then: size(theirs.len()),
                    folders: mine != theirs,
                }
            }
        }
    };
    (settings, sources)
}

/// The parts the user ticked (BK-D7). `playlists` names each playlist to bring back.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub playlists: Vec<String>,
    pub favorites: bool,
    pub history: bool,
    pub queue: bool,
    pub settings: bool,
    pub sources: bool,
}

/// `current` with the config parts `choice` names from the backup.
pub(super) fn chosen_config(
    current: &Config,
    text: &str,
    choice: &Choice,
    whole: bool,
) -> Result<Config, String> {
    let mut config = current.clone();
    if choice.sources {
        config = with_sources(&config, text)?
            .ok_or_else(|| "this backup has no sources or library folders".to_owned())?;
    }
    if choice.settings {
        config = with_settings(&config, text, whole)?.0;
    }
    Ok(config)
}

/// Whether the library now has every playlist and favorite of `backup`: then a problem
/// that lost them is over (BK-D17).
pub(super) fn holds_all(current: &Contents, backup: &Contents) -> bool {
    let live: HashSet<&str> = current.live().map(|p| p.id.as_str()).collect();
    backup.live().all(|p| live.contains(p.id.as_str()))
        && backup.favorite_keys().is_subset(&current.favorite_keys())
}

#[cfg(test)]
mod tests;
