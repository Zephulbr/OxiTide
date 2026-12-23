//! OxiTide's own playlists in `library.db` (V2-D21, V2-D23, V2-D31).
//!
//! A playlist is a row of `playlists` whose id is `oxitide:<uuid v4>`; its entries are
//! the rows of `playlist_entries` in `position` order, `0..n` with no gap. An entry keeps
//! the track's ref and a `snapshot`, the `QueueItem` JSON the row shows when its source is
//! off or the ref no longer resolves. An entry is never dropped because its ref dangles
//! (V2-D31): only the user, "Forget missing tracks" with dangling data, and removing a
//! source with its data take entries out.
//!
//! Reads go through the read connection. Every write is one `IMMEDIATE` transaction on
//! the writer thread, run from async code inside `spawn_blocking` (V2-D23), so a failed
//! step leaves the playlist as it was. A delete takes a `playlist-delete` backup set
//! first, on a plain thread; when the set cannot be taken, nothing is deleted.
//!
//! A deleted playlist stays in Recently deleted for [`DELETED_KEPT_DAYS`] days (BK-D18):
//! its row keeps its id and entries and gets a `deleted_at`. Every other read and write
//! here sees live playlists only (`deleted_at IS NULL`).
//!
//! Positions never collide inside a transaction: a rewrite stages the moved rows on
//! negative positions and flips them back ([`place`]), because the primary key
//! `(playlist_id, position)` is checked row by row.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use oxitide_audio::queue::QueueItem;
use oxitide_core::refs::is_reserved_source;
use oxitide_core::refs::lenient;
use oxitide_core::{ArtRef, Page, Paged, PlaylistRef, TrackRef};
use oxitide_local::db::rusqlite::{
    self, params, Connection, OptionalExtension, Transaction, TransactionBehavior,
};
use serde::{Deserialize, Serialize};

use super::admin::{self, on_plain_thread};
use super::backup::Subject;
use super::{Error, Layout, Library};

/// The event every playlist write ends with. Its payload is the playlist's ref, or
/// `null` when many playlists may have changed (a source's data was removed).
pub(crate) const PLAYLISTS_CHANGED_EVENT: &str = "oxitide_playlists_changed";

/// The source key of an OxiTide playlist's ref.
const SOURCE: &str = "oxitide";
/// The longest playlist name, in characters. A longer name is refused, not cut.
pub const NAME_MAX_CHARS: usize = 200;
/// The longest description, in characters.
pub const DESCRIPTION_MAX_CHARS: usize = 2000;
const NO_SUCH_PLAYLIST: &str = "no such playlist";

/// Called after a write has committed: the playlist that changed, or `None` for a change
/// across many playlists. The app's implementation emits [`PLAYLISTS_CHANGED_EVENT`];
/// tests record the calls.
pub(crate) type Notify<'a> = &'a (dyn Fn(Option<&PlaylistRef>) + Sync);

/// A playlist as the sidebar and the page header need it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlaylistDto {
    pub id: PlaylistRef,
    pub name: String,
    pub description: String,
    /// Unix milliseconds, UTC.
    pub created_at: i64,
    /// Unix milliseconds, UTC. Every write to the playlist moves it.
    pub updated_at: i64,
    /// The entries it holds.
    pub count: u32,
    /// Up to [`COVER_ARTS`] different covers from its first entries' snapshots, in
    /// position order: what the sidebar row's mosaic shows.
    pub covers: Vec<ArtRef>,
}

/// How long a deleted playlist can still be brought back (BK-D18).
pub const DELETED_KEPT_DAYS: i64 = 30;
const DAY_MS: i64 = 86_400_000;

/// A playlist in Recently deleted (BK-D18).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeletedPlaylistDto {
    pub id: PlaylistRef,
    pub name: String,
    pub count: u32,
    pub covers: Vec<ArtRef>,
    /// Unix milliseconds, UTC.
    pub deleted_at: i64,
    /// When it goes for good. Unix milliseconds, UTC.
    pub until: i64,
}

/// When a playlist deleted at `deleted_at` goes for good.
pub(super) fn kept_until(deleted_at: i64) -> i64 {
    deleted_at.saturating_add(DELETED_KEPT_DAYS * DAY_MS)
}

/// How many covers a playlist's mosaic takes.
const COVER_ARTS: usize = 4;
/// How far into a playlist its covers are looked for (the page header reads as far).
const COVER_SCAN: i64 = 40;

/// One entry of a playlist.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EntryDto {
    pub position: u32,
    pub track: TrackRef,
    /// What the row shows: the item as it was when it was added.
    pub snapshot: QueueItem,
    /// Unix milliseconds, UTC.
    pub added_at: i64,
}

/// A playlist and one page of its entries.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlaylistDetailDto {
    pub playlist: PlaylistDto,
    /// `total` is the playlist's entry count.
    pub entries: Paged<EntryDto>,
}

fn store_error(error: Error) -> String {
    format!("library.db: {error}")
}

fn now_millis() -> i64 {
    millis(SystemTime::now())
}

pub(super) fn millis(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |since| {
        i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
    })
}

/// A random version 4 UUID in its dashed form, from the OS.
fn new_uuid() -> Result<String, String> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| "the OS random source is unavailable".to_owned())?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

fn new_id() -> Result<PlaylistRef, String> {
    PlaylistRef::new(SOURCE, &new_uuid()?).map_err(|error| error.to_string())
}

/// The ref as an OxiTide playlist's, or the reason it is not one.
fn require_oxitide(id: &PlaylistRef) -> Result<(), String> {
    if id.is_source(SOURCE) {
        Ok(())
    } else {
        Err(format!("{id} is not an OxiTide playlist"))
    }
}

/// A name: trimmed, 1..=[`NAME_MAX_CHARS`] characters, refused otherwise.
pub fn valid_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    let length = name.chars().count();
    if length == 0 {
        return Err("name cannot be empty".to_owned());
    }
    if length > NAME_MAX_CHARS {
        return Err(format!("name must be at most {NAME_MAX_CHARS} characters"));
    }
    Ok(name.to_owned())
}

/// A description: trimmed, at most [`DESCRIPTION_MAX_CHARS`] characters, refused
/// otherwise. It may be empty.
pub fn valid_description(description: &str) -> Result<String, String> {
    let description = description.trim();
    if description.chars().count() > DESCRIPTION_MAX_CHARS {
        return Err(format!(
            "description must be at most {DESCRIPTION_MAX_CHARS} characters"
        ));
    }
    Ok(description.to_owned())
}

/// One entry about to be stored.
struct NewEntry {
    track_ref: String,
    snapshot: String,
}

/// The entries `items` become. A playlist holds tracks of any source, but not an app-owned
/// or URL ref, and an item Autoplay appended is stored as a plain one. The count is not
/// bounded here: the engine's queue has no cap, and "Save queue as playlist" passes it
/// whole. The phone's parser bounds what a phone sends.
fn new_entries(items: Vec<QueueItem>) -> Result<Vec<NewEntry>, String> {
    items
        .into_iter()
        .map(|mut item| {
            if is_reserved_source(item.track_id.source()) {
                return Err(format!("{} is not a track", item.track_id));
            }
            item.autoplay = false;
            Ok(NewEntry {
                track_ref: item.track_id.as_str().to_owned(),
                snapshot: serde_json::to_string(&item).map_err(|error| error.to_string())?,
            })
        })
        .collect()
}

type PlaylistRow = (String, String, String, i64, i64, i64);

const PLAYLIST_COLUMNS: &str = "p.id, p.name, p.description, p.created_at, p.updated_at,
     (SELECT COUNT(*) FROM playlist_entries e WHERE e.playlist_id = p.id)";

fn playlist_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PlaylistRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
    ))
}

/// A stored playlist as the DTO. A row whose id is not an `oxitide:` ref is left out
/// and logged; the row stays as it is.
fn dto_of(row: PlaylistRow) -> Option<PlaylistDto> {
    let (id, name, description, created_at, updated_at, count) = row;
    match PlaylistRef::parse(&id) {
        Ok(id) if id.is_source(SOURCE) => Some(PlaylistDto {
            id,
            name,
            description,
            created_at,
            updated_at,
            count: u32::try_from(count).unwrap_or(u32::MAX),
            covers: Vec::new(),
        }),
        _ => {
            tracing::warn!("a stored playlist has an id that is not an OxiTide ref: {id:?}");
            None
        }
    }
}

fn read_one(connection: &Connection, id: &str) -> rusqlite::Result<Option<PlaylistDto>> {
    let row = connection
        .query_row(
            &format!(
                "SELECT {PLAYLIST_COLUMNS} FROM playlists p
                 WHERE p.id = ?1 AND p.deleted_at IS NULL"
            ),
            [id],
            playlist_row,
        )
        .optional()?;
    let Some(mut playlist) = row.and_then(dto_of) else {
        return Ok(None);
    };
    playlist.covers = covers(connection, Some(id))?.remove(id).unwrap_or_default();
    Ok(Some(playlist))
}

/// Only the cover of a stored snapshot, read as leniently as the whole item is.
#[derive(Deserialize)]
struct SnapshotCover {
    #[serde(default, with = "lenient::opt_art")]
    cover: Option<ArtRef>,
}

/// The covers of one playlist, or of every playlist, in one query: up to
/// [`COVER_ARTS`] different ones from its first [`COVER_SCAN`] entries, in position
/// order. A snapshot that does not read gives no cover.
fn covers(
    connection: &Connection,
    id: Option<&str>,
) -> rusqlite::Result<HashMap<String, Vec<ArtRef>>> {
    let mut statement = connection.prepare_cached(
        "SELECT playlist_id, snapshot FROM playlist_entries
         WHERE position < ?1 AND (?2 IS NULL OR playlist_id = ?2)
         ORDER BY playlist_id, position",
    )?;
    let mut rows = statement.query(params![COVER_SCAN, id])?;
    let mut found: HashMap<String, Vec<ArtRef>> = HashMap::new();
    while let Some(row) = rows.next()? {
        let playlist: String = row.get(0)?;
        let snapshot: String = row.get(1)?;
        push_cover(found.entry(playlist).or_default(), &snapshot);
    }
    Ok(found)
}

/// Adds a stored snapshot's cover to a mosaic that still has room for a new one.
fn push_cover(covers: &mut Vec<ArtRef>, snapshot: &str) {
    if covers.len() >= COVER_ARTS {
        return;
    }
    if let Ok(SnapshotCover { cover: Some(cover) }) = serde_json::from_str(snapshot) {
        if !covers.contains(&cover) {
            covers.push(cover);
        }
    }
}

/// The mosaic of a playlist read from a backup, from its entries' snapshots in order.
pub(super) fn cover_arts<'a>(snapshots: impl Iterator<Item = &'a str>) -> Vec<ArtRef> {
    let mut covers = Vec::new();
    for snapshot in snapshots.take(usize::try_from(COVER_SCAN).unwrap_or(0)) {
        push_cover(&mut covers, snapshot);
    }
    covers
}

fn exists(connection: &Connection, id: &str) -> rusqlite::Result<bool> {
    connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM playlists WHERE id = ?1 AND deleted_at IS NULL)",
        [id],
        |row| row.get(0),
    )
}

fn count(connection: &Connection, id: &str) -> rusqlite::Result<i64> {
    connection.query_row(
        "SELECT COUNT(*) FROM playlist_entries WHERE playlist_id = ?1",
        [id],
        |row| row.get(0),
    )
}

fn touch(connection: &Connection, id: &str, at: i64) -> rusqlite::Result<()> {
    connection.execute(
        "UPDATE playlists SET updated_at = ?2 WHERE id = ?1",
        params![id, at],
    )?;
    Ok(())
}

/// Every playlist, the most recently changed first, with its entry count.
pub(crate) async fn list(library: &Library) -> Result<Vec<PlaylistDto>, String> {
    library
        .read(|connection| {
            let mut statement = connection.prepare_cached(&format!(
                "SELECT {PLAYLIST_COLUMNS} FROM playlists p WHERE p.deleted_at IS NULL
                 ORDER BY p.updated_at DESC, p.created_at DESC, p.id"
            ))?;
            let rows = statement
                .query_map([], playlist_row)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut covers = covers(connection, None)?;
            Ok(rows
                .into_iter()
                .filter_map(dto_of)
                .map(|mut playlist| {
                    playlist.covers = covers.remove(playlist.id.as_str()).unwrap_or_default();
                    playlist
                })
                .collect())
        })
        .await
        .map_err(store_error)
}

type EntryRow = (i64, String, String, i64);

/// The entry a stored row shows. A snapshot that does not read (damaged, or written by
/// something else) is replaced by one made from the ref, so the entry still lists. A row
/// whose ref does not parse is left out and logged; the row stays as it is.
fn entry_of(row: EntryRow) -> Option<EntryDto> {
    let (position, track_ref, snapshot, added_at) = row;
    let track = match TrackRef::parse(&track_ref) {
        Ok(track) => track,
        Err(error) => {
            tracing::warn!("a playlist entry's ref does not parse, so it is not listed: {error}");
            return None;
        }
    };
    let mut snapshot = serde_json::from_str::<QueueItem>(&snapshot)
        .unwrap_or_else(|_| fallback_item(track.clone()));
    // The ref column is the entry's identity; a snapshot that disagrees is only a label.
    snapshot.track_id = track.clone();
    Some(EntryDto {
        position: u32::try_from(position).unwrap_or(u32::MAX),
        track,
        snapshot,
        added_at,
    })
}

/// What an entry shows when its snapshot is unreadable: the ref, as the title.
fn fallback_item(track: TrackRef) -> QueueItem {
    QueueItem {
        title: track.as_str().to_owned(),
        track_id: track,
        artist: String::new(),
        album: String::new(),
        duration_secs: 0,
        cover: None,
        artist_refs: Vec::new(),
        album_id: None,
        autoplay: false,
        ordinal: None,
    }
}

/// One playlist and one page of its entries. A ref that is not an OxiTide playlist's,
/// or names none, is refused. The caller bounds the page.
pub(crate) async fn get(
    library: &Library,
    id: &PlaylistRef,
    page: Page,
) -> Result<PlaylistDetailDto, String> {
    require_oxitide(id)?;
    let key = id.as_str().to_owned();
    let found = library
        .read(move |connection| {
            let Some(playlist) = read_one(connection, &key)? else {
                return Ok(None);
            };
            let mut statement = connection.prepare_cached(
                "SELECT position, track_ref, snapshot, added_at FROM playlist_entries
                 WHERE playlist_id = ?1 ORDER BY position LIMIT ?2 OFFSET ?3",
            )?;
            let rows = statement
                .query_map(params![key, page.limit, page.offset], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })?
                .collect::<rusqlite::Result<Vec<EntryRow>>>()?;
            Ok(Some((playlist, rows)))
        })
        .await
        .map_err(store_error)?;
    let (playlist, rows) = found.ok_or_else(|| NO_SUCH_PLAYLIST.to_owned())?;
    Ok(PlaylistDetailDto {
        entries: Paged {
            items: rows.into_iter().filter_map(entry_of).collect(),
            total: playlist.count,
        },
        playlist,
    })
}

/// Runs a write on the writer thread, off the async workers (V2-D23). The job returns
/// its own refusal as the inner `Err`; it commits only when it returns `Ok(Ok(_))`, since
/// a dropped transaction rolls back.
async fn write<T, F>(library: &Arc<Library>, job: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(&mut Connection) -> rusqlite::Result<Result<T, String>> + Send + 'static,
{
    let library = Arc::clone(library);
    tauri::async_runtime::spawn_blocking(move || library.write(job))
        .await
        .map_err(|error| format!("the library write stopped: {error}"))?
        .map_err(store_error)?
}

/// Inserts `entries` at positions `start..`, in order.
fn insert_entries(
    transaction: &Transaction<'_>,
    id: &str,
    start: i64,
    entries: &[NewEntry],
    added_at: i64,
) -> rusqlite::Result<()> {
    let mut insert = transaction.prepare_cached(
        "INSERT INTO playlist_entries (playlist_id, position, track_ref, snapshot, added_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for (offset, entry) in (0_i64..).zip(entries) {
        insert.execute(params![
            id,
            start + offset,
            entry.track_ref,
            entry.snapshot,
            added_at
        ])?;
    }
    Ok(())
}

/// Moves rows to new positions inside one transaction: each pair is (the position a row
/// has, the position it gets). The new positions must be distinct and must not be held
/// by a row that stays. The moved rows are staged on negative positions first, so no
/// statement ever meets a position another row still holds.
fn place(transaction: &Transaction<'_>, id: &str, moves: &[(i64, i64)]) -> rusqlite::Result<()> {
    let moves: Vec<&(i64, i64)> = moves.iter().filter(|(from, to)| from != to).collect();
    if moves.is_empty() {
        return Ok(());
    }
    {
        let mut stage = transaction.prepare_cached(
            "UPDATE playlist_entries SET position = ?3 WHERE playlist_id = ?1 AND position = ?2",
        )?;
        for (from, to) in moves {
            stage.execute(params![id, from, -to - 1])?;
        }
    }
    transaction.execute(
        "UPDATE playlist_entries SET position = -position - 1
         WHERE playlist_id = ?1 AND position < 0",
        [id],
    )?;
    Ok(())
}

/// Renumbers a playlist's entries to `0..n`, keeping their order.
fn compact(transaction: &Transaction<'_>, id: &str) -> rusqlite::Result<()> {
    let positions = {
        let mut statement = transaction.prepare_cached(
            "SELECT position FROM playlist_entries WHERE playlist_id = ?1 ORDER BY position",
        )?;
        let rows = statement
            .query_map([id], |row| row.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows
    };
    let moves: Vec<(i64, i64)> = (0_i64..)
        .zip(positions)
        .map(|(to, from)| (from, to))
        .collect();
    place(transaction, id, &moves)
}

/// The playlist after a change, read in the transaction that made it.
fn changed(
    transaction: &Transaction<'_>,
    id: &str,
) -> rusqlite::Result<Result<PlaylistDto, String>> {
    Ok(read_one(transaction, id)?.ok_or_else(|| NO_SUCH_PLAYLIST.to_owned()))
}

/// Creates a playlist. `items` become its entries in order ("Save queue as playlist").
pub(crate) async fn create(
    library: &Arc<Library>,
    notify: Notify<'_>,
    name: &str,
    description: &str,
    items: Vec<QueueItem>,
) -> Result<PlaylistDto, String> {
    let name = valid_name(name)?;
    let description = valid_description(description)?;
    let entries = new_entries(items)?;
    let id = new_id()?;
    let now = now_millis();
    let key = id.as_str().to_owned();
    let playlist = write(library, move |connection| {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute(
            "INSERT INTO playlists (id, name, description, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?4)",
            params![key, name, description, now],
        )?;
        insert_entries(&transaction, &key, 0, &entries, now)?;
        let playlist = changed(&transaction, &key)?;
        transaction.commit()?;
        Ok(playlist)
    })
    .await?;
    notify(Some(&playlist.id));
    Ok(playlist)
}

/// Renames a playlist or changes its description; a part left `None` stays as it is.
pub(crate) async fn update(
    library: &Arc<Library>,
    notify: Notify<'_>,
    id: &PlaylistRef,
    name: Option<&str>,
    description: Option<&str>,
) -> Result<PlaylistDto, String> {
    require_oxitide(id)?;
    let name = name.map(valid_name).transpose()?;
    let description = description.map(valid_description).transpose()?;
    let key = id.as_str().to_owned();
    let now = now_millis();
    let unchanged = name.is_none() && description.is_none();
    let playlist = write(library, move |connection| {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !exists(&transaction, &key)? {
            return Ok(Err(NO_SUCH_PLAYLIST.to_owned()));
        }
        if !unchanged {
            transaction.execute(
                "UPDATE playlists SET name = COALESCE(?2, name),
                     description = COALESCE(?3, description), updated_at = ?4 WHERE id = ?1",
                params![key, name, description, now],
            )?;
        }
        let playlist = changed(&transaction, &key)?;
        transaction.commit()?;
        Ok(playlist)
    })
    .await?;
    if !unchanged {
        notify(Some(&playlist.id));
    }
    Ok(playlist)
}

/// Adds `items` at `position` (the end by default; a position past the end means the end).
/// The entries from there on move down together.
pub(crate) async fn add(
    library: &Arc<Library>,
    notify: Notify<'_>,
    id: &PlaylistRef,
    items: Vec<QueueItem>,
    position: Option<u32>,
) -> Result<PlaylistDto, String> {
    require_oxitide(id)?;
    let entries = new_entries(items)?;
    let key = id.as_str().to_owned();
    let now = now_millis();
    let nothing = entries.is_empty();
    let playlist = write(library, move |connection| {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !exists(&transaction, &key)? {
            return Ok(Err(NO_SUCH_PLAYLIST.to_owned()));
        }
        if !entries.is_empty() {
            let length = count(&transaction, &key)?;
            let at = position.map_or(length, |position| i64::from(position).min(length));
            let added = i64::try_from(entries.len()).unwrap_or(i64::MAX);
            let moves: Vec<(i64, i64)> = (at..length).map(|from| (from, from + added)).collect();
            place(&transaction, &key, &moves)?;
            insert_entries(&transaction, &key, at, &entries, now)?;
            touch(&transaction, &key, now)?;
        }
        let playlist = changed(&transaction, &key)?;
        transaction.commit()?;
        Ok(playlist)
    })
    .await?;
    if !nothing {
        notify(Some(&playlist.id));
    }
    Ok(playlist)
}

/// Removes the entries at `positions` (as the caller last read them). A position that
/// is not there refuses the whole call, so a stale list never removes the wrong entry
/// silently. The rest are renumbered `0..n`.
pub(crate) async fn remove(
    library: &Arc<Library>,
    notify: Notify<'_>,
    id: &PlaylistRef,
    positions: Vec<u32>,
) -> Result<PlaylistDto, String> {
    require_oxitide(id)?;
    let positions: BTreeSet<u32> = positions.into_iter().collect();
    let key = id.as_str().to_owned();
    let now = now_millis();
    let nothing = positions.is_empty();
    let playlist = write(library, move |connection| {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !exists(&transaction, &key)? {
            return Ok(Err(NO_SUCH_PLAYLIST.to_owned()));
        }
        let length = count(&transaction, &key)?;
        if let Some(position) = positions.iter().find(|&&at| i64::from(at) >= length) {
            return Ok(Err(format!("position {position} is not in the playlist")));
        }
        if !positions.is_empty() {
            let mut delete = transaction.prepare_cached(
                "DELETE FROM playlist_entries WHERE playlist_id = ?1 AND position = ?2",
            )?;
            for position in &positions {
                delete.execute(params![key, position])?;
            }
            drop(delete);
            compact(&transaction, &key)?;
            touch(&transaction, &key, now)?;
        }
        let playlist = changed(&transaction, &key)?;
        transaction.commit()?;
        Ok(playlist)
    })
    .await?;
    if !nothing {
        notify(Some(&playlist.id));
    }
    Ok(playlist)
}

/// Moves the entry at `from` so that it sits at `to`; the entries between shift by one.
/// Both must be inside the playlist, and `from == to` changes nothing.
pub(crate) async fn move_entry(
    library: &Arc<Library>,
    notify: Notify<'_>,
    id: &PlaylistRef,
    from: u32,
    to: u32,
) -> Result<PlaylistDto, String> {
    require_oxitide(id)?;
    let key = id.as_str().to_owned();
    let now = now_millis();
    let (source, target) = (i64::from(from), i64::from(to));
    let moved = write(library, move |connection| {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !exists(&transaction, &key)? {
            return Ok(Err(NO_SUCH_PLAYLIST.to_owned()));
        }
        let length = count(&transaction, &key)?;
        if source >= length || target >= length {
            return Ok(Err(format!(
                "position {} is not in the playlist",
                source.max(target)
            )));
        }
        if source != target {
            let mut moves = vec![(source, target)];
            if source < target {
                moves.extend((source + 1..=target).map(|at| (at, at - 1)));
            } else {
                moves.extend((target..source).map(|at| (at, at + 1)));
            }
            place(&transaction, &key, &moves)?;
            touch(&transaction, &key, now)?;
        }
        let playlist = changed(&transaction, &key)?;
        transaction.commit()?;
        Ok(playlist.map(|playlist| (playlist, source != target)))
    })
    .await?;
    let (playlist, did_move) = moved;
    if did_move {
        notify(Some(&playlist.id));
    }
    Ok(playlist)
}

/// Moves a playlist to Recently deleted after a `playlist-delete` backup set that names it,
/// and returns the set's name. It runs on a plain thread (V2-D23): the set is taken there.
/// When the set cannot be taken, or the playlist does not exist, nothing is deleted.
pub(crate) fn delete_with_backup(
    library: &Library,
    layout: &Layout,
    id: &PlaylistRef,
    now: SystemTime,
) -> Result<String, String> {
    require_oxitide(id)?;
    let key = id.as_str().to_owned();
    let probe = key.clone();
    let name: Option<String> = library
        .write(move |connection| {
            connection
                .query_row(
                    "SELECT name FROM playlists WHERE id = ?1 AND deleted_at IS NULL",
                    [&probe],
                    |row| row.get(0),
                )
                .optional()
        })
        .map_err(store_error)?;
    let Some(name) = name else {
        return Err(NO_SUCH_PLAYLIST.to_owned());
    };
    let subject = Subject {
        id: key.clone(),
        name,
    };
    let set = admin::take_delete_set(layout, subject, now)?;
    let at = millis(now);
    library
        .write(move |connection| {
            connection.execute(
                "UPDATE playlists SET deleted_at = ?2 WHERE id = ?1 AND deleted_at IS NULL",
                params![key, at],
            )
        })
        .map_err(store_error)?;
    Ok(set)
}

/// The playlists in Recently deleted, the latest deletion first. One whose time is up is
/// left out already, though its row goes at the next start ([`purge_deleted`]).
pub(crate) async fn deleted(library: &Library) -> Result<Vec<DeletedPlaylistDto>, String> {
    let now = now_millis();
    library
        .read(move |connection| {
            let mut statement = connection.prepare_cached(
                "SELECT p.id, p.name, p.deleted_at,
                     (SELECT COUNT(*) FROM playlist_entries e WHERE e.playlist_id = p.id)
                 FROM playlists p WHERE p.deleted_at IS NOT NULL ORDER BY p.deleted_at DESC, p.id",
            )?;
            let rows = statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut found = Vec::new();
            for (id, name, deleted_at, count) in rows {
                let until = kept_until(deleted_at);
                let Some(parsed) = PlaylistRef::parse(&id).ok().filter(|_| until > now) else {
                    continue;
                };
                found.push(DeletedPlaylistDto {
                    covers: covers(connection, Some(&id))?
                        .remove(&id)
                        .unwrap_or_default(),
                    id: parsed,
                    name,
                    count: u32::try_from(count).unwrap_or(u32::MAX),
                    deleted_at,
                    until,
                });
            }
            Ok(found)
        })
        .await
        .map_err(store_error)
}

/// Brings a playlist back from Recently deleted: the same playlist, with its id and tracks.
pub(crate) async fn undelete(
    library: &Arc<Library>,
    notify: Notify<'_>,
    id: &PlaylistRef,
) -> Result<PlaylistDto, String> {
    require_oxitide(id)?;
    let key = id.as_str().to_owned();
    let playlist = write(library, move |connection| {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute(
            "UPDATE playlists SET deleted_at = NULL WHERE id = ?1",
            [&key],
        )?;
        let playlist = changed(&transaction, &key)?;
        transaction.commit()?;
        Ok(playlist)
    })
    .await?;
    notify(Some(&playlist.id));
    Ok(playlist)
}

/// Removes a playlist in Recently deleted for good (*Delete now*). A live playlist is
/// refused: it goes through [`delete`] first. Backups that hold it keep it.
pub(crate) async fn delete_for_good(
    library: &Arc<Library>,
    notify: Notify<'_>,
    id: &PlaylistRef,
) -> Result<(), String> {
    require_oxitide(id)?;
    let key = id.as_str().to_owned();
    write(library, move |connection| {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let removed = remove_deleted(&transaction, "id = ?1", &key)?;
        transaction.commit()?;
        Ok(if removed == 0 {
            Err(NO_SUCH_PLAYLIST.to_owned())
        } else {
            Ok(())
        })
    })
    .await?;
    notify(Some(id));
    Ok(())
}

/// Removes every playlist whose 30 days in Recently deleted are up, and returns how many.
/// Blocking (V2-D23).
pub(crate) fn purge_deleted(library: &Library, now: SystemTime) -> Result<usize, Error> {
    let before = millis(now).saturating_sub(DELETED_KEPT_DAYS * DAY_MS);
    library.write(move |connection| {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let removed = remove_deleted(&transaction, "deleted_at <= ?1", before)?;
        transaction.commit()?;
        Ok(removed)
    })
}

/// Removes the deleted playlists `which` matches, with their entries.
fn remove_deleted(
    transaction: &Transaction<'_>,
    which: &str,
    argument: impl rusqlite::ToSql,
) -> rusqlite::Result<usize> {
    transaction.execute(
        &format!(
            "DELETE FROM playlist_entries WHERE playlist_id IN
             (SELECT id FROM playlists WHERE deleted_at IS NOT NULL AND {which})"
        ),
        params![argument],
    )?;
    transaction.execute(
        &format!("DELETE FROM playlists WHERE deleted_at IS NOT NULL AND {which}"),
        params![argument],
    )
}
/// Deletes a playlist (see [`delete_with_backup`]) and tells the UI.
pub(crate) async fn delete(
    library: Arc<Library>,
    layout: Layout,
    notify: Notify<'_>,
    id: &PlaylistRef,
) -> Result<String, String> {
    let target = id.clone();
    let set =
        on_plain_thread(move || delete_with_backup(&library, &layout, &target, SystemTime::now()))
            .await??;
    notify(Some(id));
    Ok(set)
}

/// The playlists that hold an entry matching `select`, as a set of ids.
fn playlists_of(
    transaction: &Transaction<'_>,
    select: &str,
    argument: &str,
) -> rusqlite::Result<BTreeSet<String>> {
    let mut statement = transaction.prepare_cached(select)?;
    let ids = statement
        .query_map([argument], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<BTreeSet<_>>>()?;
    Ok(ids)
}

/// What a deletion across playlists leaves to do: renumber each playlist it took entries
/// from, and mark it changed.
fn settle(
    transaction: &Transaction<'_>,
    affected: &BTreeSet<String>,
    at: i64,
) -> rusqlite::Result<()> {
    for id in affected {
        compact(transaction, id)?;
        touch(transaction, id, at)?;
    }
    Ok(())
}

/// Deletes the entries of the source whose refs start with `prefix` (`local:`) in the
/// caller's transaction, renumbers the playlists they left, and returns the count
/// (V2-D31, V2-D38). The playlists stay, even when they end up empty.
pub(crate) fn delete_entries_with_prefix(
    transaction: &Transaction<'_>,
    prefix: &str,
    at: i64,
) -> rusqlite::Result<u64> {
    let affected = playlists_of(
        transaction,
        "SELECT DISTINCT playlist_id FROM playlist_entries
         WHERE substr(track_ref, 1, length(?1)) = ?1",
        prefix,
    )?;
    let deleted = transaction.execute(
        "DELETE FROM playlist_entries WHERE substr(track_ref, 1, length(?1)) = ?1",
        [prefix],
    )?;
    settle(transaction, &affected, at)?;
    Ok(u64::try_from(deleted).unwrap_or(0))
}

/// Deletes the entries whose track ref is one of `refs`, in the caller's transaction,
/// renumbers the playlists they left, and returns the count (V2-D31).
pub(crate) fn delete_entries_for_refs(
    transaction: &Transaction<'_>,
    refs: &[String],
    at: i64,
) -> rusqlite::Result<u64> {
    let mut affected = BTreeSet::new();
    let mut deleted = 0_u64;
    for reference in refs {
        affected.extend(playlists_of(
            transaction,
            "SELECT DISTINCT playlist_id FROM playlist_entries WHERE track_ref = ?1",
            reference,
        )?);
        let rows = transaction.execute(
            "DELETE FROM playlist_entries WHERE track_ref = ?1",
            [reference],
        )?;
        deleted += u64::try_from(rows).unwrap_or(0);
    }
    settle(transaction, &affected, at)?;
    Ok(deleted)
}

/// The distinct refs of the entries whose ref starts with `prefix`.
pub(crate) fn entry_refs_with_prefix(
    connection: &Connection,
    prefix: &str,
) -> rusqlite::Result<Vec<String>> {
    let mut statement = connection.prepare_cached(
        "SELECT DISTINCT track_ref FROM playlist_entries
         WHERE substr(track_ref, 1, length(?1)) = ?1 ORDER BY track_ref",
    )?;
    let refs = statement
        .query_map([prefix], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(refs)
}

/// The clock the hooks stamp a changed playlist with.
pub(crate) fn clock() -> i64 {
    now_millis()
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use oxitide_audio::queue::QueueItem;
    use oxitide_core::{AlbumRef, ArtRef, ArtistLink, ArtistRef, Page, PlaylistRef, TrackRef};
    use oxitide_local::db::rusqlite::{Connection, OpenFlags};

    use super::super::favorites::testing::{at, Fixture};
    use super::super::testing::day;
    use super::*;

    fn track_item(reference: &str, title: &str) -> QueueItem {
        QueueItem {
            track_id: TrackRef::parse(reference).unwrap(),
            title: title.to_owned(),
            artist: "Artist".to_owned(),
            album: "Album".to_owned(),
            duration_secs: 180,
            cover: Some(ArtRef::from_legacy_str("660f113b-e63f-4c2b-a021-33350ca6948b").unwrap()),
            artist_refs: vec![ArtistLink {
                artist: ArtistRef::tidal(7),
                name: "Artist".to_owned(),
            }],
            album_id: Some(AlbumRef::tidal(9)),
            autoplay: false,
            ordinal: None,
        }
    }

    fn tidal(number: u64) -> QueueItem {
        track_item(&format!("tidal:{number}"), &format!("Track {number}"))
    }

    fn page(offset: u32, limit: u32) -> Page {
        Page { offset, limit }
    }

    /// A library in a temp folder and a recorder for the event seam.
    struct Harness {
        fixture: Fixture,
        events: Mutex<Vec<Option<String>>>,
    }

    impl Harness {
        fn new(tag: &str) -> Self {
            Self {
                fixture: Fixture::new(tag),
                events: Mutex::new(Vec::new()),
            }
        }

        fn store(&self) -> Arc<Library> {
            self.fixture.store()
        }

        fn run<F: std::future::Future>(&self, future: F) -> F::Output {
            self.fixture.run(future)
        }

        fn notify(&self, id: Option<&PlaylistRef>) {
            self.events
                .lock()
                .unwrap()
                .push(id.map(|id| id.as_str().to_owned()));
        }

        fn events(&self) -> Vec<Option<String>> {
            std::mem::take(&mut *self.events.lock().unwrap())
        }

        fn create(&self, name: &str, items: Vec<QueueItem>) -> PlaylistDto {
            let notify = |id: Option<&PlaylistRef>| self.notify(id);
            self.run(create(&self.store(), &notify, name, "", items))
                .expect("create")
        }

        fn add(&self, id: &PlaylistRef, items: Vec<QueueItem>, at: Option<u32>) -> PlaylistDto {
            let notify = |id: Option<&PlaylistRef>| self.notify(id);
            self.run(add(&self.store(), &notify, id, items, at))
                .expect("add")
        }

        fn remove(&self, id: &PlaylistRef, positions: Vec<u32>) -> Result<PlaylistDto, String> {
            let notify = |id: Option<&PlaylistRef>| self.notify(id);
            self.run(remove(&self.store(), &notify, id, positions))
        }

        fn move_entry(&self, id: &PlaylistRef, from: u32, to: u32) -> Result<PlaylistDto, String> {
            let notify = |id: Option<&PlaylistRef>| self.notify(id);
            self.run(move_entry(&self.store(), &notify, id, from, to))
        }

        fn detail(&self, id: &PlaylistRef, offset: u32, limit: u32) -> PlaylistDetailDto {
            self.run(get(&self.store(), id, page(offset, limit)))
                .expect("get")
        }

        /// The titles in order, read straight off the first 200 entries.
        fn titles(&self, id: &PlaylistRef) -> Vec<String> {
            self.detail(id, 0, 200)
                .entries
                .items
                .into_iter()
                .map(|entry| entry.snapshot.title)
                .collect()
        }

        /// The stored positions of a playlist, in order.
        fn positions(&self, id: &PlaylistRef) -> Vec<i64> {
            let key = id.as_str().to_owned();
            self.rows(move |connection| {
                let mut statement = connection.prepare(
                    "SELECT position FROM playlist_entries WHERE playlist_id = ?1 ORDER BY position",
                )?;
                let rows = statement
                    .query_map([key], |row| row.get::<_, i64>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows)
            })
        }

        fn rows<T: Send + 'static>(
            &self,
            job: impl FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
        ) -> T {
            self.run(self.store().read(job)).expect("read")
        }
    }

    /// A TIDAL item whose cover is `art` (a small number made into a cover uuid), or none.
    fn with_cover(number: u64, art: Option<u8>) -> QueueItem {
        QueueItem {
            cover: art.map(art_of),
            ..tidal(number)
        }
    }

    fn art_of(art: u8) -> ArtRef {
        ArtRef::from_legacy_str(&format!("00000000-0000-4000-8000-0000000000{art:02x}")).unwrap()
    }

    #[test]
    fn the_list_carries_up_to_four_different_covers_from_the_first_entries() {
        let harness = Harness::new("pl-covers");
        let mixed = harness.create(
            "Mixed",
            vec![
                with_cover(1, Some(1)),
                with_cover(2, None),
                with_cover(3, Some(1)),
                with_cover(4, Some(2)),
                with_cover(5, Some(3)),
                with_cover(6, Some(4)),
                with_cover(7, Some(5)),
            ],
        );
        let wanted: Vec<ArtRef> = (1..=4).map(art_of).collect();
        assert_eq!(
            mixed.covers, wanted,
            "four, in order, repeats and gaps skipped"
        );
        let one = harness.create("One", vec![with_cover(8, Some(9)), with_cover(9, Some(9))]);
        assert_eq!(one.covers, vec![art_of(9)]);
        let empty = harness.create("Empty", Vec::new());
        assert!(empty.covers.is_empty());

        let listed = harness.run(list(&harness.store())).expect("list");
        let covers_of = |name: &str| {
            listed
                .iter()
                .find(|playlist| playlist.name == name)
                .map(|playlist| playlist.covers.clone())
                .unwrap()
        };
        assert_eq!(covers_of("Mixed"), wanted);
        assert_eq!(covers_of("One"), vec![art_of(9)]);
        assert!(covers_of("Empty").is_empty());

        // An edit moves them: the first entry goes, so the mosaic starts at the next cover.
        harness.remove(&mixed.id, vec![0]).expect("remove");
        let listed = harness.run(list(&harness.store())).expect("list");
        let after = &listed.iter().find(|p| p.id == mixed.id).unwrap().covers;
        assert_eq!(
            after,
            &(1..=4).map(art_of).collect::<Vec<_>>(),
            "1 is still third"
        );
        harness.remove(&mixed.id, vec![1]).expect("remove");
        let listed = harness.run(list(&harness.store())).expect("list");
        let after = &listed.iter().find(|p| p.id == mixed.id).unwrap().covers;
        assert_eq!(after, &(2..=5).map(art_of).collect::<Vec<_>>());
    }

    fn ids(items: &[PlaylistDto]) -> Vec<String> {
        items.iter().map(|item| item.name.clone()).collect()
    }

    #[test]
    fn a_playlist_is_created_listed_read_updated_and_counted() {
        let harness = Harness::new("pl-crud");
        let notify = |id: Option<&PlaylistRef>| harness.notify(id);
        let created = harness
            .run(create(
                &harness.store(),
                &notify,
                "  Road trip  ",
                " for the car ",
                vec![tidal(1), tidal(2), tidal(3)],
            ))
            .expect("create");
        assert_eq!(created.name, "Road trip", "the name is trimmed");
        assert_eq!(created.description, "for the car");
        assert_eq!(created.count, 3);
        assert!(created.id.is_source("oxitide"));
        assert_eq!(created.created_at, created.updated_at);
        assert_eq!(harness.events(), [Some(created.id.as_str().to_owned())]);

        let listed = harness.run(list(&harness.store())).expect("list");
        assert_eq!(listed, std::slice::from_ref(&created));

        let detail = harness.detail(&created.id, 0, 50);
        assert_eq!(detail.playlist, created);
        assert_eq!(detail.entries.total, 3);
        assert_eq!(
            detail
                .entries
                .items
                .iter()
                .map(|entry| (entry.position, entry.track.as_str().to_owned()))
                .collect::<Vec<_>>(),
            [
                (0, "tidal:1".to_owned()),
                (1, "tidal:2".to_owned()),
                (2, "tidal:3".to_owned())
            ]
        );
        assert_eq!(
            detail.entries.items[0].snapshot,
            tidal(1),
            "the snapshot is the item, with its artist and album refs"
        );

        std::thread::sleep(Duration::from_millis(3));
        let renamed = harness
            .run(update(
                &harness.store(),
                &notify,
                &created.id,
                Some("Road trip 2"),
                None,
            ))
            .expect("rename");
        assert_eq!(renamed.name, "Road trip 2");
        assert_eq!(renamed.description, "for the car", "a part left out stays");
        assert!(renamed.updated_at > created.updated_at);
        assert_eq!(renamed.created_at, created.created_at);
        assert_eq!(harness.events().len(), 1);

        let described = harness
            .run(update(
                &harness.store(),
                &notify,
                &created.id,
                None,
                Some(""),
            ))
            .expect("describe");
        assert_eq!(described.description, "", "an empty description clears it");
        assert_eq!(described.name, "Road trip 2");
        harness.events();

        let unchanged = harness
            .run(update(&harness.store(), &notify, &created.id, None, None))
            .expect("nothing to change");
        assert_eq!(unchanged, described);
        assert!(harness.events().is_empty(), "no write, no event");
    }

    #[test]
    fn the_list_is_newest_first_and_duplicate_names_are_allowed() {
        let harness = Harness::new("pl-order");
        let first = harness.create("Same", vec![]);
        std::thread::sleep(Duration::from_millis(3));
        let second = harness.create("Same", vec![tidal(1)]);
        assert_ne!(first.id, second.id, "ids differ");
        std::thread::sleep(Duration::from_millis(3));
        let third = harness.create("Other", vec![]);
        let listed = harness.run(list(&harness.store())).expect("list");
        assert_eq!(
            listed.iter().map(|item| &item.id).collect::<Vec<_>>(),
            [&third.id, &second.id, &first.id]
        );
        std::thread::sleep(Duration::from_millis(3));
        harness.add(&first.id, vec![tidal(2)], None);
        let listed = harness.run(list(&harness.store())).expect("list");
        assert_eq!(
            listed[0].id, first.id,
            "a write moves the playlist to the front"
        );
        assert_eq!(ids(&listed), ["Same", "Other", "Same"]);
    }

    #[test]
    fn names_are_trimmed_and_refused_not_cut() {
        let harness = Harness::new("pl-names");
        let notify = |id: Option<&PlaylistRef>| harness.notify(id);
        for bad in ["", "   ", "\t\n"] {
            assert!(
                harness
                    .run(create(&harness.store(), &notify, bad, "", vec![]))
                    .is_err(),
                "{bad:?} is empty"
            );
        }
        let longest = "é".repeat(NAME_MAX_CHARS);
        let made = harness
            .run(create(&harness.store(), &notify, &longest, "", vec![]))
            .expect("200 characters is allowed, counted in characters not bytes");
        assert_eq!(made.name, longest);
        let too_long = "é".repeat(NAME_MAX_CHARS + 1);
        let error = harness
            .run(create(&harness.store(), &notify, &too_long, "", vec![]))
            .unwrap_err();
        assert!(error.contains("at most 200"), "{error}");
        assert!(harness
            .run(update(
                &harness.store(),
                &notify,
                &made.id,
                Some(&too_long),
                None
            ))
            .is_err());
        assert!(harness
            .run(update(&harness.store(), &notify, &made.id, Some(" "), None))
            .is_err());
        assert!(harness
            .run(create(
                &harness.store(),
                &notify,
                "ok",
                &"d".repeat(DESCRIPTION_MAX_CHARS + 1),
                vec![]
            ))
            .is_err());
        assert_eq!(
            harness.run(list(&harness.store())).unwrap().len(),
            1,
            "a refused name created nothing"
        );
        assert_eq!(harness.events().len(), 1);
    }

    #[test]
    fn items_must_be_tracks_and_a_queue_of_any_length_is_taken() {
        let harness = Harness::new("pl-items");
        let notify = |id: Option<&PlaylistRef>| harness.notify(id);
        let app_owned = QueueItem {
            track_id: TrackRef::parse("oxitide:abc").unwrap(),
            ..tidal(1)
        };
        assert!(harness
            .run(create(
                &harness.store(),
                &notify,
                "p",
                "",
                vec![tidal(1), app_owned]
            ))
            .is_err());
        assert!(
            harness.run(list(&harness.store())).unwrap().is_empty(),
            "a refused item creates nothing, not even the playlist"
        );
        // The engine's queue has no length cap, so "Save queue as playlist" takes any queue.
        let many: Vec<QueueItem> = (0..12_000_u64).map(tidal).collect();
        let big = harness
            .run(create(&harness.store(), &notify, "big", "", many))
            .expect("a queue of any length");
        assert_eq!(big.count, 12_000);
        assert_eq!(
            harness.detail(&big.id, 11_990, 50).entries.items.len(),
            10,
            "the tail pages"
        );

        let mut autoplayed = tidal(5);
        autoplayed.autoplay = true;
        let made = harness.create("p", vec![autoplayed]);
        assert!(
            !harness.detail(&made.id, 0, 10).entries.items[0]
                .snapshot
                .autoplay,
            "an Autoplay item is stored as a plain one"
        );
    }

    #[test]
    fn add_appends_inserts_and_keeps_positions_dense() {
        let harness = Harness::new("pl-add");
        let made = harness.create("p", vec![tidal(1), tidal(2), tidal(3)]);
        let id = made.id;
        let after = harness.add(&id, vec![tidal(4), tidal(5)], None);
        assert_eq!(after.count, 5);
        assert_eq!(
            harness.titles(&id),
            ["Track 1", "Track 2", "Track 3", "Track 4", "Track 5"]
        );

        harness.add(&id, vec![tidal(10), tidal(11)], Some(1));
        assert_eq!(
            harness.titles(&id),
            ["Track 1", "Track 10", "Track 11", "Track 2", "Track 3", "Track 4", "Track 5"]
        );
        harness.add(&id, vec![tidal(0)], Some(0));
        harness.add(&id, vec![tidal(99)], Some(1000));
        let titles = harness.titles(&id);
        assert_eq!(titles.first().map(String::as_str), Some("Track 0"));
        assert_eq!(
            titles.last().map(String::as_str),
            Some("Track 99"),
            "a position past the end appends"
        );
        assert_eq!(harness.positions(&id), (0..9).collect::<Vec<i64>>());

        harness.events();
        let same = harness.add(&id, vec![], Some(0));
        assert_eq!(same.count, 9);
        assert!(harness.events().is_empty(), "adding nothing writes nothing");

        let missing = PlaylistRef::parse("oxitide:11111111-1111-4111-8111-111111111111").unwrap();
        let notify = |id: Option<&PlaylistRef>| harness.notify(id);
        let error = harness
            .run(add(
                &harness.store(),
                &notify,
                &missing,
                vec![tidal(1)],
                None,
            ))
            .unwrap_err();
        assert!(error.contains("no such playlist"), "{error}");
    }

    #[test]
    fn remove_deletes_the_named_positions_and_renumbers() {
        let harness = Harness::new("pl-remove");
        let made = harness.create("p", (1..=6).map(tidal).collect());
        let id = made.id;
        let after = harness.remove(&id, vec![4, 1, 1]).expect("remove");
        assert_eq!(after.count, 4, "a repeated position counts once");
        assert_eq!(
            harness.titles(&id),
            ["Track 1", "Track 3", "Track 4", "Track 6"]
        );
        assert_eq!(harness.positions(&id), [0, 1, 2, 3]);

        harness.events();
        let error = harness.remove(&id, vec![0, 4]).unwrap_err();
        assert!(error.contains("position 4"), "{error}");
        assert_eq!(
            harness.titles(&id).len(),
            4,
            "an out-of-range position refuses the whole call, nothing is removed"
        );
        assert!(harness.events().is_empty());

        harness.remove(&id, vec![]).expect("nothing to remove");
        assert!(harness.events().is_empty());
        harness.remove(&id, vec![0, 1, 2, 3]).expect("remove all");
        assert_eq!(harness.detail(&id, 0, 10).playlist.count, 0);
        assert!(
            harness.run(list(&harness.store())).unwrap().len() == 1,
            "an empty playlist stays"
        );
    }

    #[test]
    fn move_puts_the_entry_at_its_target_and_shifts_the_ones_between() {
        let harness = Harness::new("pl-move");
        let made = harness.create("p", (1..=5).map(tidal).collect());
        let id = made.id;
        harness.move_entry(&id, 0, 3).expect("down");
        assert_eq!(
            harness.titles(&id),
            ["Track 2", "Track 3", "Track 4", "Track 1", "Track 5"]
        );
        harness.move_entry(&id, 4, 1).expect("up");
        assert_eq!(
            harness.titles(&id),
            ["Track 2", "Track 5", "Track 3", "Track 4", "Track 1"]
        );
        harness.move_entry(&id, 1, 0).expect("neighbours");
        assert_eq!(harness.titles(&id)[..2], ["Track 5", "Track 2"]);
        assert_eq!(harness.positions(&id), [0, 1, 2, 3, 4]);

        harness.events();
        harness.move_entry(&id, 2, 2).expect("no move");
        assert!(harness.events().is_empty(), "no change, no event");
        assert!(harness.move_entry(&id, 5, 0).is_err());
        assert!(harness.move_entry(&id, 0, 5).is_err());
        assert_eq!(harness.positions(&id), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn paging_reads_a_slice_and_reports_the_whole_total() {
        let harness = Harness::new("pl-paging");
        let made = harness.create("p", (1..=25).map(tidal).collect());
        let id = made.id;
        let first = harness.detail(&id, 0, 10);
        assert_eq!(first.entries.total, 25);
        assert_eq!(first.entries.items.len(), 10);
        let last = harness.detail(&id, 20, 10);
        assert_eq!(last.entries.items.len(), 5);
        assert_eq!(last.entries.items[0].position, 20);
        assert_eq!(last.entries.items[0].snapshot.title, "Track 21");
        let past = harness.detail(&id, 40, 10);
        assert!(past.entries.items.is_empty());
        assert_eq!(past.entries.total, 25);
    }

    #[test]
    fn a_dangling_or_unreadable_entry_still_lists_with_its_snapshot() {
        let harness = Harness::new("pl-dangling");
        // A local track the index has never heard of, and a TIDAL one with a source that
        // is not even registered here: both keep their rows and their snapshots.
        let made = harness.create(
            "p",
            vec![
                track_item("local:0000000000000000000000000000dead", "Gone track"),
                track_item("jellyfin:xyz", "From another source"),
            ],
        );
        let id = made.id.clone();
        let key = id.as_str().to_owned();
        harness.fixture.execute(
            "INSERT INTO playlist_entries (playlist_id, position, track_ref, snapshot, added_at)
             SELECT id, 2, 'tidal:5', '{}', 0 FROM playlists;
             INSERT INTO playlist_entries (playlist_id, position, track_ref, snapshot, added_at)
             SELECT id, 3, 'tidal:6', 'not json', 0 FROM playlists;",
        );
        let detail = harness.detail(&id, 0, 10);
        assert_eq!(detail.entries.total, 4);
        let titles: Vec<&str> = detail
            .entries
            .items
            .iter()
            .map(|entry| entry.snapshot.title.as_str())
            .collect();
        assert_eq!(
            titles,
            ["Gone track", "From another source", "tidal:5", "tidal:6"],
            "an unreadable snapshot shows the ref"
        );
        assert_eq!(detail.entries.items[3].track.as_str(), "tidal:6");
        let _ = key;
    }

    #[test]
    fn every_command_refuses_a_ref_that_is_not_an_oxitide_playlist() {
        let harness = Harness::new("pl-foreign");
        let tidal_playlist =
            PlaylistRef::parse("tidal:660f113b-e63f-4c2b-a021-33350ca6948b").unwrap();
        let notify = |id: Option<&PlaylistRef>| harness.notify(id);
        let store = harness.store();
        assert!(harness
            .run(get(&store, &tidal_playlist, page(0, 10)))
            .is_err());
        assert!(harness
            .run(update(&store, &notify, &tidal_playlist, Some("x"), None))
            .is_err());
        assert!(harness
            .run(add(&store, &notify, &tidal_playlist, vec![tidal(1)], None))
            .is_err());
        assert!(harness
            .run(remove(&store, &notify, &tidal_playlist, vec![0]))
            .is_err());
        assert!(harness
            .run(move_entry(&store, &notify, &tidal_playlist, 0, 1))
            .is_err());
        assert!(harness.events().is_empty());
    }

    #[test]
    fn a_write_that_fails_part_way_leaves_the_playlist_as_it_was() {
        let harness = Harness::new("pl-atomic");
        let made = harness.create("p", (1..=4).map(tidal).collect());
        let id = made.id;
        // A trigger that refuses the third insert of an add: the first two inserts, and the
        // shift of the entries below them, must roll back with it.
        harness.fixture.execute(
            "CREATE TRIGGER refuse_track_99 BEFORE INSERT ON playlist_entries
             WHEN NEW.track_ref = 'tidal:99' BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        );
        let notify = |id: Option<&PlaylistRef>| harness.notify(id);
        harness.events();
        let error = harness
            .run(add(
                &harness.store(),
                &notify,
                &id,
                vec![tidal(10), tidal(11), tidal(99)],
                Some(1),
            ))
            .unwrap_err();
        assert!(error.contains("refused"), "{error}");
        assert_eq!(
            harness.titles(&id),
            ["Track 1", "Track 2", "Track 3", "Track 4"]
        );
        assert_eq!(harness.positions(&id), [0, 1, 2, 3]);
        assert!(
            harness.events().is_empty(),
            "a failed write announces nothing"
        );
    }

    #[test]
    fn delete_takes_a_playlist_delete_set_first_and_then_deletes_with_the_entries() {
        let harness = Harness::new("pl-delete");
        let keep = harness.create("keep", vec![tidal(1)]);
        let made = harness.create("gone", vec![tidal(2), tidal(3)]);
        harness.events();
        let layout = harness.fixture.layout();
        let notify = |id: Option<&PlaylistRef>| harness.notify(id);

        let set = harness
            .run(delete(harness.store(), layout.clone(), &notify, &made.id))
            .expect("delete");
        assert_eq!(harness.events(), [Some(made.id.as_str().to_owned())]);
        assert!(set.ends_with("-playlist-delete"), "{set}");
        let listed = harness.run(list(&harness.store())).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, keep.id);
        assert!(harness
            .run(get(&harness.store(), &made.id, page(0, 10)))
            .is_err());
        assert_eq!(
            harness.positions(&made.id),
            [0, 1],
            "its entries wait with it in Recently deleted"
        );

        // The set was taken before the delete: its copy still holds the playlist and both
        // of its entries.
        let copy = layout.backups.join(&set).join("library.db");
        let connection = Connection::open_with_flags(
            &copy,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .expect("open the set's copy");
        let (playlists, entries): (i64, i64) = connection
            .query_row(
                "SELECT (SELECT COUNT(*) FROM playlists), (SELECT COUNT(*) FROM playlist_entries)",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            (playlists, entries),
            (2, 3),
            "the copy is from before the delete"
        );
        let manifest = std::fs::read_to_string(layout.backups.join(&set).join("manifest.json"))
            .expect("manifest");
        assert!(manifest.contains("\"playlist-delete\""), "{manifest}");
        assert!(manifest.contains("\"gone\""), "it names the playlist");
    }

    #[test]
    fn a_deleted_playlist_comes_back_whole_or_goes_after_its_30_days() {
        let harness = Harness::new("pl-recently-deleted");
        let made = harness.create("Road trip", vec![tidal(2), tidal(3)]);
        let layout = harness.fixture.layout();
        let notify = |id: Option<&PlaylistRef>| harness.notify(id);
        let delete_now = || {
            harness
                .run(delete(harness.store(), layout.clone(), &notify, &made.id))
                .expect("delete")
        };
        let store = harness.store();

        delete_now();
        harness.events();
        let waiting = harness.run(deleted(&store)).unwrap();
        assert_eq!(waiting.len(), 1);
        assert_eq!(
            (waiting[0].name.as_str(), waiting[0].count),
            ("Road trip", 2)
        );
        assert_eq!(waiting[0].covers.len(), 1);
        assert_eq!(waiting[0].until - waiting[0].deleted_at, 30 * 86_400_000);
        assert!(
            harness
                .run(add(&store, &notify, &made.id, vec![tidal(4)], None))
                .is_err(),
            "nothing is added to it meanwhile"
        );

        let back = harness
            .run(undelete(&store, &notify, &made.id))
            .expect("back");
        assert_eq!((back.id.clone(), back.count), (made.id.clone(), 2));
        assert_eq!(harness.events().len(), 1);
        assert!(harness.run(deleted(&store)).unwrap().is_empty());
        assert!(
            harness
                .run(delete_for_good(&store, &notify, &made.id))
                .is_err(),
            "a live playlist is not deleted for good"
        );

        delete_now();
        let soon = SystemTime::now() + Duration::from_secs(29 * 86_400);
        assert_eq!(purge_deleted(&store, soon).unwrap(), 0);
        let late = SystemTime::now() + Duration::from_secs(31 * 86_400);
        assert_eq!(purge_deleted(&store, late).unwrap(), 1);
        assert!(harness.run(undelete(&store, &notify, &made.id)).is_err());
        assert_eq!(harness.positions(&made.id), Vec::<i64>::new());
    }

    #[test]
    fn delete_for_good_removes_only_that_playlist() {
        let harness = Harness::new("pl-for-good");
        let keep = harness.create("keep", vec![tidal(1)]);
        let gone = harness.create("gone", vec![tidal(2)]);
        let layout = harness.fixture.layout();
        let notify = |id: Option<&PlaylistRef>| harness.notify(id);
        let store = harness.store();
        harness
            .run(delete(store.clone(), layout, &notify, &gone.id))
            .expect("delete");
        harness
            .run(delete_for_good(&store, &notify, &gone.id))
            .expect("for good");
        assert!(harness.run(deleted(&store)).unwrap().is_empty());
        assert_eq!(harness.positions(&keep.id), [0]);
    }

    #[test]
    fn a_refused_backup_refuses_the_delete() {
        let harness = Harness::new("pl-delete-refused");
        let made = harness.create("p", vec![tidal(1)]);
        harness.events();
        // `backups` is a file, so no set can be created in it.
        let mut layout = harness.fixture.layout();
        let blocker = layout.backups.with_file_name("not-a-folder");
        std::fs::write(&blocker, b"x").expect("blocker");
        layout.backups = blocker;
        let notify = |id: Option<&PlaylistRef>| harness.notify(id);

        let error = harness
            .run(delete(harness.store(), layout, &notify, &made.id))
            .unwrap_err();
        assert!(error.contains("nothing was changed"), "{error}");
        assert_eq!(
            harness.run(list(&harness.store())).unwrap().len(),
            1,
            "the playlist is still there"
        );
        assert_eq!(harness.positions(&made.id), [0], "and so is its entry");
        assert!(harness.events().is_empty());
    }

    #[test]
    fn deleting_an_unknown_playlist_takes_no_backup() {
        let harness = Harness::new("pl-delete-unknown");
        let layout = harness.fixture.layout();
        let missing = PlaylistRef::parse("oxitide:11111111-1111-4111-8111-111111111111").unwrap();
        let notify = |id: Option<&PlaylistRef>| harness.notify(id);
        let error = harness
            .run(delete(harness.store(), layout.clone(), &notify, &missing))
            .unwrap_err();
        assert!(error.contains("no such playlist"), "{error}");
        assert!(
            !layout.backups.exists()
                || std::fs::read_dir(&layout.backups).unwrap().next().is_none(),
            "no set was taken"
        );
        assert!(harness.events().is_empty());
        let foreign = PlaylistRef::parse("tidal:660f113b-e63f-4c2b-a021-33350ca6948b").unwrap();
        assert!(harness
            .run(delete(harness.store(), layout, &notify, &foreign))
            .is_err());
    }

    #[test]
    fn delete_with_backup_runs_on_a_plain_thread_only() {
        // The backup refuses a thread inside an async runtime (V2-D23); the async `delete`
        // reaches it only through `on_plain_thread`, so it works from a runtime thread,
        // and the direct call from one is refused before anything is deleted.
        let harness = Harness::new("pl-delete-thread");
        let made = harness.create("p", vec![tidal(1)]);
        let layout = harness.fixture.layout();
        let store = harness.store();
        let id = made.id.clone();
        let inside = harness.run(async {
            let probe = Arc::clone(&store);
            delete_with_backup(&probe, &layout, &id, day(0))
        });
        assert!(inside.is_err(), "refused inside the runtime");
        assert_eq!(
            harness.run(list(&harness.store())).unwrap().len(),
            1,
            "and nothing was deleted"
        );
    }

    #[test]
    fn a_stored_playlist_survives_a_reopen_with_its_entries_in_order() {
        use super::super::open;
        use super::super::testing::Scratch;

        let scratch = Scratch::new("pl-reopen");
        let layout = scratch.layout();
        let id = {
            let library = Arc::new(open(&layout, day(0)).expect("open"));
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let notify = |_: Option<&PlaylistRef>| {};
            runtime
                .block_on(create(
                    &library,
                    &notify,
                    "kept",
                    "",
                    (1..=3).map(tidal).collect(),
                ))
                .expect("create")
                .id
        };
        let library = Arc::new(open(&layout, day(1)).expect("reopen"));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let detail = runtime
            .block_on(get(&library, &id, page(0, 10)))
            .expect("read");
        assert_eq!(detail.playlist.name, "kept");
        assert_eq!(detail.entries.items.len(), 3);
    }

    #[test]
    fn uuids_are_version_4_and_not_repeated() {
        let first = new_uuid().unwrap();
        let second = new_uuid().unwrap();
        assert_ne!(first, second);
        assert_eq!(first.len(), 36);
        assert_eq!(first.as_bytes()[14], b'4', "version 4");
        assert!(matches!(first.as_bytes()[19], b'8' | b'9' | b'a' | b'b'));
        assert!(PlaylistRef::parse(&format!("oxitide:{first}")).is_ok());
    }

    #[test]
    fn removing_a_source_deletes_exactly_its_entries_and_renumbers() {
        let harness = Harness::new("pl-remove-source");
        let local = |n: u32| track_item(&format!("local:{n:032x}"), &format!("Local {n}"));
        let a = harness.create("a", vec![tidal(1), local(1), tidal(2), local(2), tidal(3)]);
        let b = harness.create("b", vec![tidal(4), tidal(5)]);
        let c = harness.create("c", vec![local(3)]);
        let before = harness.run(list(&harness.store())).unwrap();
        std::thread::sleep(Duration::from_millis(3));

        let removed = super::super::favorites::remove_source_rows(&harness.store(), "local")
            .expect("the rows");
        assert_eq!(removed.playlist_entries, 3);
        assert_eq!(harness.titles(&a.id), ["Track 1", "Track 2", "Track 3"]);
        assert_eq!(harness.positions(&a.id), [0, 1, 2]);
        assert_eq!(harness.titles(&b.id), ["Track 4", "Track 5"]);
        assert_eq!(
            harness.positions(&c.id),
            Vec::<i64>::new(),
            "a playlist left empty stays"
        );
        let after = harness.run(list(&harness.store())).unwrap();
        let updated = |items: &[PlaylistDto], id: &PlaylistRef| {
            items.iter().find(|item| &item.id == id).unwrap().updated_at
        };
        assert!(updated(&after, &a.id) > updated(&before, &a.id));
        assert_eq!(
            updated(&after, &b.id),
            updated(&before, &b.id),
            "an untouched playlist is not marked changed"
        );
        assert_eq!(harness.run(list(&harness.store())).unwrap().len(), 3);
    }

    #[test]
    fn forgetting_dangling_data_deletes_the_entries_of_tracks_with_no_file_and_renumbers() {
        use super::super::favorites::{forget_dangling, Dangling, Item};

        let harness = Harness::new("pl-forget");
        let fixture = &harness.fixture;
        let kept = at(fixture, "Kept/1.flac", 1, "Kept", 1);
        let gone = at(fixture, "Gone/1.flac", 2, "Gone", 1);
        let other_gone = at(fixture, "Gone/2.flac", 3, "Gone", 2);
        fixture
            .favorite(Item::Track(gone.clone()))
            .expect("favorite");
        let item = |reference: &TrackRef, title: &str| track_item(reference.as_str(), title);
        let made = harness.create(
            "mix",
            vec![
                item(&kept, "Kept"),
                tidal(7),
                item(&gone, "Gone"),
                item(&other_gone, "Also gone"),
                item(&gone, "Gone again"),
                tidal(8),
            ],
        );
        fixture.remove("Gone/1.flac");
        fixture.remove("Gone/2.flac");

        let outcome = forget_dangling(&harness.store(), &fixture.index()).expect("the pass");
        assert_eq!(
            outcome,
            Dangling {
                refound: 0,
                favorites: 1,
                playlist_entries: 3
            }
        );
        assert_eq!(harness.titles(&made.id), ["Kept", "Track 7", "Track 8"]);
        assert_eq!(
            harness.positions(&made.id),
            [0, 1, 2],
            "the remaining entries are renumbered"
        );
        assert_eq!(
            forget_dangling(&harness.store(), &fixture.index()).expect("again"),
            Dangling::default()
        );
    }

    #[test]
    fn the_notify_seam_is_called_once_per_successful_write_with_the_playlist() {
        let harness = Harness::new("pl-events");
        let made = harness.create("p", vec![tidal(1), tidal(2)]);
        let key = [Some(made.id.as_str().to_owned())];
        assert_eq!(harness.events(), key);
        harness.add(&made.id, vec![tidal(3)], None);
        assert_eq!(harness.events(), key);
        harness.remove(&made.id, vec![0]).unwrap();
        assert_eq!(harness.events(), key);
        harness.move_entry(&made.id, 0, 1).unwrap();
        assert_eq!(harness.events(), key);
        let notify = |id: Option<&PlaylistRef>| harness.notify(id);
        harness
            .run(update(
                &harness.store(),
                &notify,
                &made.id,
                Some("renamed"),
                None,
            ))
            .unwrap();
        assert_eq!(harness.events(), key);
    }
}
