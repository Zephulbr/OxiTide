//! Local favorites in `library.db` (V2-D12, V2-D23).
//!
//! A favorite is a row of the `favorites` table, keyed by kind and ref; Local's
//! rows are the ones whose ref starts `local:`. An album or artist favorite also
//! keeps up to five track refs, its anchors, so that when its ref stops resolving
//! (its tags were changed outside OxiTide) it can be re-found as the album or
//! artist its anchors now belong to. Re-find never deletes a row. A favorite
//! whose anchors give no clear answer keeps its row, and shows as unavailable.
//!
//! The store takes the catalog from its caller and reads `local.db` only through
//! it, so favorites can be read and removed while `local.db` is not open. Reads
//! go through the read connection; writes go through the writer, on a blocking
//! thread, one transaction per change (V2-D23).

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use oxitide_core::{
    AlbumRef, ArtistRef, FavoriteRefs, Library as CatalogLibrary, Metadata, Page, SortDirection,
    SourceError, TrackQuery, TrackRef, TrackSort, TrackSummary,
};
use oxitide_local::audio_key::LOCAL_SOURCE_KEY;
use oxitide_local::catalog::LocalCatalog;
use oxitide_local::db::rusqlite::{self, params, Connection, Transaction, TransactionBehavior};
use oxitide_local::index::Index;

use super::{playlists, Error, Library};
use crate::sources::local::LocalLibrary;

/// The most anchors a favorite album or artist keeps (V2-D12).
const ANCHORS: usize = 5;
/// How many of an artist's track rows are read at a time while looking for anchors.
const ARTIST_PAGE: u32 = 50;

/// The `kind` column: a track, album or artist favorite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Track,
    Album,
    Artist,
}

impl Kind {
    fn column(self) -> &'static str {
        match self {
            Kind::Track => "track",
            Kind::Album => "album",
            Kind::Artist => "artist",
        }
    }

    fn from_column(text: &str) -> Option<Self> {
        match text {
            "track" => Some(Kind::Track),
            "album" => Some(Kind::Album),
            "artist" => Some(Kind::Artist),
            _ => None,
        }
    }
}

/// One favorite a caller sets or clears.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Item {
    Track(TrackRef),
    Album(AlbumRef),
    Artist(ArtistRef),
}

impl Item {
    fn kind(&self) -> Kind {
        match self {
            Item::Track(_) => Kind::Track,
            Item::Album(_) => Kind::Album,
            Item::Artist(_) => Kind::Artist,
        }
    }

    fn source(&self) -> &str {
        match self {
            Item::Track(track) => track.source(),
            Item::Album(album) => album.source(),
            Item::Artist(artist) => artist.source(),
        }
    }

    fn reference(&self) -> &str {
        match self {
            Item::Track(track) => track.as_str(),
            Item::Album(album) => album.as_str(),
            Item::Artist(artist) => artist.as_str(),
        }
    }
}

/// One stored favorite, as the reads need it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    kind: Kind,
    reference: String,
    /// The anchors of an album or artist favorite; none for a track.
    anchors: Vec<TrackRef>,
}

/// Every Local favorite, oldest first. A row whose anchors do not parse is still
/// a favorite: it is answered without anchors, and nothing is rewritten.
fn read_rows(connection: &Connection) -> rusqlite::Result<Vec<Row>> {
    let mut statement = connection.prepare_cached(
        "SELECT kind, ref, anchors FROM favorites
         WHERE substr(ref, 1, 6) = 'local:'
         ORDER BY added_at, kind, ref",
    )?;
    let stored = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(stored
        .into_iter()
        .filter_map(|(kind, reference, anchors)| {
            Some(Row {
                kind: Kind::from_column(&kind)?,
                reference,
                anchors: parse_anchors(anchors.as_deref()),
            })
        })
        .collect())
}

/// The anchors a stored JSON list names: track refs, at most [`ANCHORS`].
fn parse_anchors(text: Option<&str>) -> Vec<TrackRef> {
    let Some(text) = text else {
        return Vec::new();
    };
    match serde_json::from_str::<Vec<String>>(text) {
        Ok(refs) => distinct(
            refs.iter()
                .filter_map(|reference| TrackRef::parse(reference).ok()),
        ),
        Err(error) => {
            tracing::warn!("a local favorite's anchors do not parse, so it has none: {error}");
            Vec::new()
        }
    }
}

/// The answer's refs. A stored ref that does not parse is left out and logged; its
/// row stays as it is.
fn refs_of(rows: Vec<Row>) -> FavoriteRefs {
    let mut refs = FavoriteRefs {
        tracks: Vec::new(),
        albums: Vec::new(),
        artists: Vec::new(),
    };
    for row in rows {
        match row.kind {
            Kind::Track => match TrackRef::parse(&row.reference) {
                Ok(track) => refs.tracks.push(track),
                Err(error) => tracing::warn!("a local track favorite is not a ref: {error}"),
            },
            Kind::Album => match AlbumRef::parse(&row.reference) {
                Ok(album) => refs.albums.push(album),
                Err(error) => tracing::warn!("a local album favorite is not a ref: {error}"),
            },
            Kind::Artist => match ArtistRef::parse(&row.reference) {
                Ok(artist) => refs.artists.push(artist),
                Err(error) => tracing::warn!("a local artist favorite is not a ref: {error}"),
            },
        }
    }
    refs
}

/// Stores a favorite in one transaction. A repeat keeps the row it has, so its
/// `added_at` and anchors stay.
fn insert(
    connection: &mut Connection,
    kind: Kind,
    reference: &str,
    anchors: Option<&str>,
    added_at: i64,
) -> rusqlite::Result<()> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    transaction.execute(
        "INSERT INTO favorites (kind, ref, added_at, anchors) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(kind, ref) DO NOTHING",
        params![kind.column(), reference, added_at, anchors],
    )?;
    transaction.commit()
}

/// Clears a favorite in one transaction. Clearing a favorite that is not set is
/// not an error.
fn delete(connection: &mut Connection, kind: Kind, reference: &str) -> rusqlite::Result<()> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    transaction.execute(
        "DELETE FROM favorites WHERE kind = ?1 AND ref = ?2",
        params![kind.column(), reference],
    )?;
    transaction.commit()
}

/// Moves a stale favorite to the ref it now resolves to, in one transaction.
/// Returns whether the row moved. A row is never deleted: when the target is
/// already a favorite, or the row is gone, nothing changes and the answer is
/// `false`.
fn retarget(
    connection: &mut Connection,
    kind: Kind,
    from: &str,
    to: &str,
) -> rusqlite::Result<bool> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let moved = retarget_in(&transaction, kind, from, to)?;
    transaction.commit()?;
    Ok(moved)
}

/// [`retarget`] inside the caller's transaction.
fn retarget_in(
    transaction: &Transaction<'_>,
    kind: Kind,
    from: &str,
    to: &str,
) -> rusqlite::Result<bool> {
    let taken: bool = transaction.query_row(
        "SELECT EXISTS (SELECT 1 FROM favorites WHERE kind = ?1 AND ref = ?2)",
        params![kind.column(), to],
        |row| row.get(0),
    )?;
    Ok(!taken
        && transaction.execute(
            "UPDATE favorites SET ref = ?3 WHERE kind = ?1 AND ref = ?2",
            params![kind.column(), from, to],
        )? == 1)
}

/// A favorite album or artist that moved to the ref its anchors now belong to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Moved {
    /// `album` or `artist`.
    pub kind: &'static str,
    pub from: String,
    pub to: String,
}

/// After the tag editor saved files (V2-D12, V2-D39): the favorite albums and
/// artists whose ref stopped resolving move to the album or artist their anchors
/// now belong to (the rule of the later re-find, so the two never disagree), all
/// in one transaction. A favorite whose answer is not clear, or whose target is
/// already a favorite, stays as it is. The caller holds the scan gate, so the index
/// does not change while this decides. Runs on a plain thread (the writer).
pub(crate) fn move_after_edit(library: &Library, index: &Index) -> Result<Vec<Moved>, String> {
    let planned: Vec<(Kind, String, String)> = stored_rows(library)?
        .iter()
        .filter(|row| row.kind != Kind::Track)
        .filter_map(|row| refound_sync(index, row).map(|to| (row.kind, row.reference.clone(), to)))
        .collect();
    if planned.is_empty() {
        return Ok(Vec::new());
    }
    library
        .write(move |connection| {
            let transaction =
                connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let mut moved = Vec::new();
            for (kind, from, to) in planned {
                if retarget_in(&transaction, kind, &from, &to)? {
                    moved.push(Moved {
                        kind: kind.column(),
                        from,
                        to,
                    });
                }
            }
            transaction.commit()?;
            Ok(moved)
        })
        .map_err(|error| format!("library.db: {error}"))
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

/// The anchors as the `anchors` column stores them: a JSON list of track refs.
fn anchors_text(anchors: &[TrackRef]) -> String {
    let refs: Vec<&str> = anchors.iter().map(TrackRef::as_str).collect();
    serde_json::to_string(&refs).unwrap_or_else(|_| "[]".to_owned())
}

/// The first [`ANCHORS`] distinct tracks of `tracks`, in order.
fn distinct(tracks: impl IntoIterator<Item = TrackRef>) -> Vec<TrackRef> {
    let mut anchors: Vec<TrackRef> = Vec::with_capacity(ANCHORS);
    for track in tracks {
        if anchors.len() == ANCHORS {
            break;
        }
        if !anchors.contains(&track) {
            anchors.push(track);
        }
    }
    anchors
}

fn store_error(error: Error) -> SourceError {
    SourceError::Other(format!("library.db: {error}"))
}

/// Runs a write on the writer thread, off the async workers (V2-D23).
async fn write<T, F>(library: &Arc<Library>, job: F) -> Result<T, SourceError>
where
    T: Send + 'static,
    F: FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
{
    let library = Arc::clone(library);
    tauri::async_runtime::spawn_blocking(move || library.write(job))
        .await
        .map_err(|error| SourceError::Other(format!("the library write stopped: {error}")))?
        .map_err(store_error)
}

/// Every favorite, as refs (V2-D12). With a catalog, a favorite album or artist
/// whose ref no longer resolves is re-found first, and the answer is read again
/// so that it shows what is stored. Without one, the rows are answered as stored.
pub(crate) async fn read_set(
    library: Arc<Library>,
    catalog: Option<Arc<LocalLibrary>>,
) -> Result<FavoriteRefs, SourceError> {
    let mut rows = library.read(read_rows).await.map_err(store_error)?;
    if let Some(local) = catalog {
        let mut moved = false;
        for row in &rows {
            if row.kind != Kind::Track && refind(&library, &local.catalog, row).await {
                moved = true;
            }
        }
        if moved {
            rows = library.read(read_rows).await.map_err(store_error)?;
        }
    }
    Ok(refs_of(rows))
}

/// Sets or clears one favorite (V2-D12). Clearing needs only the library, so a
/// favorite can always be removed. A track is stored without looking at
/// `local.db`. An album or artist needs the catalog for its anchors, and an
/// album or artist the catalog does not know is refused.
pub(crate) async fn set(
    library: Arc<Library>,
    catalog: Result<Arc<LocalLibrary>, SourceError>,
    item: Item,
    favorite: bool,
) -> Result<(), SourceError> {
    if item.source() != LOCAL_SOURCE_KEY {
        return Err(SourceError::Unsupported(format!(
            "Local cannot hold {}",
            item.reference()
        )));
    }
    let kind = item.kind();
    let reference = item.reference().to_owned();
    if !favorite {
        return write(&library, move |connection| {
            delete(connection, kind, &reference)
        })
        .await;
    }
    let anchors = match &item {
        Item::Track(_) => None,
        Item::Album(album) => {
            let local = catalog?;
            Some(anchors_text(&album_anchors(&local, album).await?))
        }
        Item::Artist(artist) => {
            let local = catalog?;
            Some(anchors_text(&artist_anchors(&local, artist).await?))
        }
    };
    let added_at = now_millis();
    write(&library, move |connection| {
        insert(connection, kind, &reference, anchors.as_deref(), added_at)
    })
    .await
}

/// The first anchors of an album: its first distinct tracks in album order. An
/// album the catalog does not know is `NotFound`.
async fn album_anchors(
    local: &LocalLibrary,
    album: &AlbumRef,
) -> Result<Vec<TrackRef>, SourceError> {
    let detail = CatalogLibrary::album(&local.catalog, album).await?;
    Ok(distinct(detail.tracks.into_iter().map(|track| track.track)))
}

/// The first anchors of an artist: its first distinct tracks in album order on
/// which it is a track artist, read a page at a time. An artist the catalog does
/// not know is `NotFound`. An artist with no track credits gets none, and then
/// its row is kept as it is if its name goes.
async fn artist_anchors(
    local: &LocalLibrary,
    artist: &ArtistRef,
) -> Result<Vec<TrackRef>, SourceError> {
    CatalogLibrary::artist(&local.catalog, artist).await?;
    let mut anchors: Vec<TrackRef> = Vec::new();
    let mut offset: u32 = 0;
    loop {
        let page = CatalogLibrary::tracks(
            &local.catalog,
            &TrackQuery {
                sort: TrackSort::Album,
                direction: SortDirection::Ascending,
                filter: None,
                artist: Some(artist.clone()),
                album: None,
                genres: Vec::new(),
                page: Page {
                    offset,
                    limit: ARTIST_PAGE,
                },
            },
        )
        .await?;
        let total = page.total;
        let fetched = page.items.len();
        for track in page.items {
            let credited = track.artists.iter().any(|link| link.artist == *artist);
            if credited && !anchors.contains(&track.track) {
                anchors.push(track.track);
            }
            if anchors.len() == ANCHORS {
                break;
            }
        }
        offset = offset.saturating_add(ARTIST_PAGE);
        if anchors.len() == ANCHORS || fetched == 0 || offset >= total {
            break;
        }
    }
    anchors.truncate(ANCHORS);
    Ok(anchors)
}

/// Re-finds one stale favorite album or artist (V2-D12). Returns whether its row
/// moved. Nothing is written unless the answer is clear.
async fn refind(library: &Arc<Library>, catalog: &LocalCatalog, row: &Row) -> bool {
    let Some(new_ref) = refound_ref(catalog, row).await else {
        return false;
    };
    let kind = row.kind;
    let from = row.reference.clone();
    let to = new_ref.clone();
    match write(library, move |connection| {
        retarget(connection, kind, &from, &to)
    })
    .await
    {
        Ok(true) => {
            tracing::info!(?kind, "a stale local favorite was re-found");
            true
        }
        Ok(false) => false,
        Err(error) => {
            tracing::warn!("a stale local favorite could not be re-found: {error}");
            false
        }
    }
}

/// The ref a stale favorite is re-found under: the album or artist that strictly
/// the most of its resolving anchors now belong to. A tie, or no resolving
/// anchor, has no answer.
async fn refound_ref(catalog: &LocalCatalog, row: &Row) -> Option<String> {
    if row.anchors.is_empty() || !is_gone(catalog, row).await {
        return None;
    }
    let summaries = match Metadata::track_summaries(catalog, &row.anchors).await {
        Ok(summaries) => summaries,
        Err(error) => {
            tracing::warn!("a stale local favorite's anchors could not be read: {error}");
            return None;
        }
    };
    let votes = votes(row.kind, &summaries);
    let winner = strict_plurality(&votes)?;
    (winner != row.reference).then(|| winner.to_owned())
}

/// Whether the catalog no longer has the album or artist a favorite names. Only a
/// definite `NotFound` says so; any other failure leaves the favorite as it is.
async fn is_gone(catalog: &LocalCatalog, row: &Row) -> bool {
    let answer = match row.kind {
        Kind::Album => match AlbumRef::parse(&row.reference) {
            Ok(album) => CatalogLibrary::album(catalog, &album).await.map(drop),
            Err(_) => return false,
        },
        Kind::Artist => match ArtistRef::parse(&row.reference) {
            Ok(artist) => CatalogLibrary::artist(catalog, &artist).await.map(drop),
            Err(_) => return false,
        },
        Kind::Track => return false,
    };
    match answer {
        Ok(()) => false,
        Err(SourceError::NotFound(_)) => true,
        Err(error) => {
            tracing::warn!("a local favorite could not be checked against the catalog: {error}");
            false
        }
    }
}

/// What each resolving anchor votes for: its album, or each artist credited on it
/// (an artist once per anchor).
fn votes(kind: Kind, summaries: &[Option<TrackSummary>]) -> Vec<String> {
    let mut votes = Vec::new();
    for summary in summaries.iter().flatten() {
        match kind {
            Kind::Album => {
                votes.extend(
                    summary
                        .album_ref
                        .as_ref()
                        .map(|album| album.as_str().to_owned()),
                );
            }
            Kind::Artist => {
                let mut credited: Vec<&str> = Vec::new();
                for link in &summary.artists {
                    let id = link.artist.as_str();
                    if !credited.contains(&id) {
                        credited.push(id);
                        votes.push(id.to_owned());
                    }
                }
            }
            Kind::Track => {}
        }
    }
    votes
}

/// The one candidate with strictly the most votes, or `None` on a tie.
fn strict_plurality(votes: &[String]) -> Option<&str> {
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for vote in votes {
        match counts
            .iter_mut()
            .find(|(candidate, _)| *candidate == vote.as_str())
        {
            Some((_, count)) => *count += 1,
            None => counts.push((vote.as_str(), 1)),
        }
    }
    let best = counts.iter().map(|(_, count)| *count).max()?;
    let mut leaders = counts.iter().filter(|(_, count)| *count == best);
    let (candidate, _) = leaders.next()?;
    leaders.next().is_none().then_some(*candidate)
}

/// What a forget-missing pass did to the Local favorites (V2-D12, V2-D31).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Dangling {
    /// Stale albums and artists that moved to the item their anchors now belong to.
    pub refound: u64,
    /// Favorites removed: their item is gone and no anchor finds it again.
    pub favorites: u64,
    /// Local playlist entries removed: their track has no file left (V2-D31). The
    /// playlists stay, renumbered.
    pub playlist_entries: u64,
}

/// Removes the Local favorites whose item is gone, after the stale albums and
/// artists were re-found where their anchors allow it (V2-D31, "also remove dangling
/// favorites"). Dangling means: a track with no location left, or an album or artist
/// the index no longer knows (and that no anchor found again). A favorite the index
/// cannot answer for is kept. Every removal is one transaction. The caller runs this
/// on the scan thread, between scans, so the index does not change while it decides.
pub(crate) fn forget_dangling(library: &Library, index: &Index) -> Result<Dangling, String> {
    let mut dangling = Dangling::default();
    let rows = stored_rows(library)?;
    // A stale album or artist that an anchor can find again is not dangling, even when
    // its target is already a favorite and the row stays where it is (V2-D12).
    let mut findable: Vec<(Kind, String)> = Vec::new();
    for row in rows.iter().filter(|row| row.kind != Kind::Track) {
        let Some(new_ref) = refound_sync(index, row) else {
            continue;
        };
        findable.push((row.kind, row.reference.clone()));
        let (kind, from, to) = (row.kind, row.reference.clone(), new_ref);
        let moved = library
            .write(move |connection| retarget(connection, kind, &from, &to))
            .map_err(|error| format!("library.db: {error}"))?;
        if moved {
            dangling.refound += 1;
        }
    }
    let rows = if dangling.refound > 0 {
        stored_rows(library)?
    } else {
        rows
    };
    let gone: Vec<(Kind, String)> = rows
        .into_iter()
        .filter(|row| {
            !findable
                .iter()
                .any(|(kind, reference)| *kind == row.kind && *reference == row.reference)
        })
        .filter(|row| is_dangling(index, row))
        .map(|row| (row.kind, row.reference))
        .collect();
    let entries = dangling_entry_refs(library, index)?;
    if gone.is_empty() && entries.is_empty() {
        return Ok(dangling);
    }
    // The favorites and the playlist entries go together: one transaction, so a failure
    // leaves both as they were.
    let (favorites, playlist_entries) = library
        .write(move |connection| {
            let transaction =
                connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let favorites = delete_all(&transaction, &gone)?;
            let playlist_entries =
                playlists::delete_entries_for_refs(&transaction, &entries, playlists::clock())?;
            transaction.commit()?;
            Ok((favorites, playlist_entries))
        })
        .map_err(|error| format!("library.db: {error}"))?;
    dangling.favorites = favorites;
    dangling.playlist_entries = playlist_entries;
    Ok(dangling)
}

/// The refs of the Local tracks in playlists that no longer resolve: the same rule as
/// a dangling track favorite. A track the index cannot answer for is kept. Read on the
/// writer, so the decision sees what the writer has committed.
fn dangling_entry_refs(library: &Library, index: &Index) -> Result<Vec<String>, String> {
    let prefix = format!("{LOCAL_SOURCE_KEY}:");
    let refs = library
        .write(move |connection| playlists::entry_refs_with_prefix(connection, &prefix))
        .map_err(|error| format!("library.db: {error}"))?;
    Ok(refs
        .into_iter()
        .filter(|reference| track_is_dangling(index, reference))
        .collect())
}

/// Every Local favorite row, read on the writer, so the decision sees the rows as
/// the writer has committed them.
fn stored_rows(library: &Library) -> Result<Vec<Row>, String> {
    library
        .write(|connection| read_rows(connection))
        .map_err(|error| format!("library.db: {error}"))
}

/// Whether the index no longer has the item a favorite names. A track is gone when
/// it has no location; an album or artist, when the index does not know it. A read
/// that fails is not a verdict, so the favorite is kept.
fn is_dangling(index: &Index, row: &Row) -> bool {
    match row.kind {
        Kind::Track => track_is_dangling(index, &row.reference),
        Kind::Album | Kind::Artist => is_gone_sync(index, row),
    }
}

/// Whether the index no longer has a track a favorite or a playlist entry names: it is
/// unknown, or has no location left. A ref that does not parse, or a read that fails, is
/// not a verdict, so the row is kept.
fn track_is_dangling(index: &Index, reference: &str) -> bool {
    match TrackRef::parse(reference) {
        Ok(track) => match index.track(&track) {
            Ok(None) => true,
            Ok(Some(found)) => found.locations.is_empty(),
            Err(_) => false,
        },
        Err(_) => false,
    }
}

/// Whether the index does not know the album or artist a favorite names. Only a
/// definite "not there" says so.
fn is_gone_sync(index: &Index, row: &Row) -> bool {
    match row.kind {
        Kind::Album => match AlbumRef::parse(&row.reference) {
            Ok(album) => matches!(index.album_detail(&album), Ok(None)),
            Err(_) => false,
        },
        Kind::Artist => match ArtistRef::parse(&row.reference) {
            Ok(artist) => matches!(index.artist_detail(&artist), Ok(None)),
            Err(_) => false,
        },
        Kind::Track => false,
    }
}

/// The ref a stale album or artist is re-found under, decided from the index with the
/// rule of `refound_ref`: the one item most of its resolving anchors now belong to.
fn refound_sync(index: &Index, row: &Row) -> Option<String> {
    if row.anchors.is_empty() || !is_gone_sync(index, row) {
        return None;
    }
    let summaries = index.track_summaries(&row.anchors).ok()?;
    let ballots = votes(row.kind, &summaries);
    let winner = strict_plurality(&ballots)?;
    (winner != row.reference).then(|| winner.to_owned())
}

/// What removing a source took out of `library.db` (V2-D38).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SourceRows {
    pub favorites: u64,
    pub playlist_entries: u64,
    /// Tag-health ignores deleted: Local's only (V2-D40).
    pub ignores: u64,
}

/// Deletes the favorites and playlist entries of the source `key` (their refs start
/// `key:`), in one transaction (V2-D38). The playlists the entries leave are renumbered
/// `0..n` in the same transaction and marked changed; they stay, even when empty. TIDAL
/// keeps its favorites on its servers, so for TIDAL no row matches. Removing Local also
/// deletes every tag-health ignore, in the same transaction: an ignore names a subject
/// that is an album ref or a name with no `local:` prefix, so it is deleted by source, not
/// by prefix. Runs on the writer, so on a plain thread.
pub(crate) fn remove_source_rows(library: &Library, key: &str) -> Result<SourceRows, String> {
    let prefix = format!("{key}:");
    let is_local = key == LOCAL_SOURCE_KEY;
    library
        .write(move |connection| {
            let transaction =
                connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let favorites = transaction.execute(
                "DELETE FROM favorites WHERE substr(ref, 1, length(?1)) = ?1",
                params![prefix],
            )?;
            let playlist_entries =
                playlists::delete_entries_with_prefix(&transaction, &prefix, playlists::clock())?;
            let ignores = if is_local {
                super::tag_health::delete_all(&transaction)?
            } else {
                0
            };
            transaction.commit()?;
            Ok(SourceRows {
                favorites: u64::try_from(favorites).unwrap_or(0),
                playlist_entries,
                ignores,
            })
        })
        .map_err(|error| format!("library.db: {error}"))
}

/// Clears each favorite in `targets` in the caller's transaction, and counts the rows
/// removed.
fn delete_all(transaction: &Transaction<'_>, targets: &[(Kind, String)]) -> rusqlite::Result<u64> {
    let mut removed = 0_u64;
    for (kind, reference) in targets {
        let rows = transaction.execute(
            "DELETE FROM favorites WHERE kind = ?1 AND ref = ?2",
            params![kind.column(), reference],
        )?;
        removed += u64::try_from(rows).unwrap_or(0);
    }
    Ok(removed)
}

#[cfg(test)]
pub(crate) mod testing {
    use std::future::Future;
    use std::sync::Arc;

    use oxitide_core::{AlbumRef, ArtistRef, Metadata, SourceError, TrackRef};
    use oxitide_local::audio_key::AudioKey;
    use oxitide_local::catalog::LocalCatalog;
    use oxitide_local::db::rusqlite;
    use oxitide_local::index::{Index, KeyedLocation, LocationKey, NewLocation};
    use oxitide_local::tags::FileTags;
    use oxitide_local::volume::{LibraryRoot, VolumeId};

    use super::Item;
    use crate::library::testing::{day, Scratch};
    use crate::library::{open, Layout, Library};
    use crate::sources::local::testing::FakeLookup;
    use crate::sources::local::LocalLibrary;

    /// The tags of one track in the fixture: its artist, its album and its number.
    #[derive(Debug, Clone)]
    pub struct Meta {
        artist: String,
        album: String,
        number: u32,
    }

    impl Meta {
        pub fn of(artist: &str, album: &str, number: u32) -> Self {
            Self {
                artist: artist.to_owned(),
                album: album.to_owned(),
                number,
            }
        }

        fn tags(&self) -> FileTags {
            FileTags {
                title: Some(format!("Track {}", self.number)),
                artist: Some(self.artist.clone()),
                artists: vec![self.artist.clone()],
                album: Some(self.album.clone()),
                album_artist: Some(self.artist.clone()),
                track_number: Some(self.number),
                ..FileTags::default()
            }
        }
    }

    /// A library and a `local.db` in a temp folder, with one catalog over the
    /// index. The library is opened before any runtime exists, as the app does it.
    pub struct Fixture {
        store: Arc<Library>,
        local: Arc<LocalLibrary>,
        index: Arc<Index>,
        root: LibraryRoot,
        runtime: tokio::runtime::Runtime,
        layout: Layout,
        _scratch: Scratch,
    }

    impl Fixture {
        pub fn new(tag: &str) -> Self {
            let scratch = Scratch::new(tag);
            let layout = scratch.layout();
            let store = Arc::new(open(&layout, day(0)).expect("open library.db"));
            let index = Arc::new(
                Index::open(scratch.root().join("local.db"))
                    .expect("open local.db")
                    .index,
            );
            let root = LibraryRoot {
                volume: VolumeId::from_stored("linux-uuid:00000000-0000-0000-0000-0000000000f1"),
                path_in_volume: "Music".to_owned(),
                label: None,
            };
            let catalog = catalog_over(&index, &root);
            Self {
                store,
                local: Arc::new(LocalLibrary { catalog }),
                index,
                root,
                runtime: tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("a runtime"),
                layout,
                _scratch: scratch,
            }
        }

        /// Where the fixture's `library.db` and its backup sets live.
        pub fn layout(&self) -> Layout {
            self.layout.clone()
        }

        /// A second catalog over the same index, for a source to own.
        pub fn catalog(&self) -> LocalCatalog {
            catalog_over(&self.index, &self.root)
        }

        pub fn store(&self) -> Arc<Library> {
            Arc::clone(&self.store)
        }

        /// The index the catalog reads: the scan thread's view of `local.db`.
        pub fn index(&self) -> Arc<Index> {
            Arc::clone(&self.index)
        }

        pub fn local(&self) -> Arc<LocalLibrary> {
            Arc::clone(&self.local)
        }

        pub fn run<F: Future>(&self, future: F) -> F::Output {
            self.runtime.block_on(future)
        }

        /// Adds a track at `relative`, or retags the file there when it exists. The
        /// audio key is the track: the same key is the same track.
        pub fn put(&self, relative: &str, key: u128, meta: &Meta) -> TrackRef {
            let tags = meta.tags();
            let location = self.location(relative);
            self.index
                .add_location(NewLocation {
                    location: location.clone(),
                    size: 1,
                    mtime: 1,
                    tags: tags.clone(),
                    art: None,
                })
                .expect("add the location");
            self.index
                .attach_audio_key(KeyedLocation {
                    location,
                    key: AudioKey::Packets(key),
                    tags,
                })
                .expect("attach the audio key")
        }

        pub fn remove(&self, relative: &str) {
            assert!(self
                .index
                .remove_location(self.location(relative))
                .expect("remove the location"));
        }

        fn location(&self, relative: &str) -> LocationKey {
            LocationKey {
                root: self.root.clone(),
                relative_path: relative.to_owned(),
            }
        }

        /// The track ref of audio key `key`.
        pub fn track(&self, key: u128) -> TrackRef {
            AudioKey::Packets(key).track_ref()
        }

        /// The album track `key` belongs to now, as the catalog answers.
        pub fn album_of(&self, key: u128) -> AlbumRef {
            self.summary(key).album_ref.expect("the track has an album")
        }

        /// The artist track `key` is credited to now, as the catalog answers.
        pub fn artist_of(&self, key: u128) -> ArtistRef {
            self.summary(key)
                .artists
                .first()
                .expect("the track has an artist")
                .artist
                .clone()
        }

        fn summary(&self, key: u128) -> oxitide_core::TrackSummary {
            self.run(Metadata::track_summaries(
                &self.local.catalog,
                &[self.track(key)],
            ))
            .expect("the catalog answers")
            .remove(0)
            .expect("the track is indexed")
        }

        pub fn favorite(&self, item: Item) -> Result<(), SourceError> {
            self.run(super::set(self.store(), Ok(self.local()), item, true))
        }

        /// A favorite set or cleared while `local.db` is not open.
        pub fn without_catalog(&self, item: Item, favorite: bool) -> Result<(), SourceError> {
            self.run(super::set(
                self.store(),
                Err(SourceError::Unavailable(
                    "the local library is still opening".to_owned(),
                )),
                item,
                favorite,
            ))
        }

        pub fn unfavorite(&self, item: Item) -> Result<(), SourceError> {
            self.run(super::set(self.store(), Ok(self.local()), item, false))
        }

        /// The favorites as the catalog-aware read answers them (re-find on).
        pub fn refs(&self) -> oxitide_core::FavoriteRefs {
            self.run(super::read_set(self.store(), Some(self.local())))
                .expect("read the favorites")
        }

        /// The favorites as the rows hold them (no re-find).
        pub fn stored_refs(&self) -> oxitide_core::FavoriteRefs {
            self.run(super::read_set(self.store(), None))
                .expect("read the favorites")
        }

        /// Every row of the table, as `(kind, ref, anchors)`, read on the read
        /// connection.
        pub fn rows(&self) -> Vec<(String, String, Option<String>)> {
            self.store
                .reader
                .call(|connection| {
                    let mut statement = connection
                        .prepare("SELECT kind, ref, anchors FROM favorites ORDER BY kind, ref")?;
                    let rows = statement
                        .query_map([], |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, String>(1)?,
                                row.get::<_, Option<String>>(2)?,
                            ))
                        })?
                        .collect::<rusqlite::Result<Vec<_>>>()?;
                    Ok(rows)
                })
                .expect("read the rows")
        }

        /// How many tag-health ignores the table holds.
        pub fn ignore_count(&self) -> i64 {
            self.store
                .reader
                .call(|connection| {
                    connection.query_row("SELECT COUNT(*) FROM tag_health_ignores", [], |row| {
                        row.get(0)
                    })
                })
                .expect("count the ignores")
        }

        /// Runs one SQL batch through the writer (tests only).
        pub fn execute(&self, sql: &'static str) {
            self.store
                .write(move |connection| connection.execute_batch(sql))
                .expect("the raw statement");
        }

        /// The anchors a stored row holds, as the track ref texts in order.
        pub fn anchors_of(&self, kind: &str, reference: &str) -> Vec<String> {
            let (_, _, anchors) = self
                .rows()
                .into_iter()
                .find(|(stored_kind, stored_ref, _)| {
                    stored_kind.as_str() == kind && stored_ref.as_str() == reference
                })
                .unwrap_or_else(|| panic!("no {kind} row for {reference}"));
            serde_json::from_str(&anchors.expect("the row has anchors"))
                .expect("the anchors are a JSON list")
        }
    }

    fn catalog_over(index: &Arc<Index>, root: &LibraryRoot) -> LocalCatalog {
        LocalCatalog::new(
            Arc::clone(index),
            FakeLookup::with(Vec::new()),
            vec![root.clone()],
        )
        .expect("the catalog's reader")
    }

    /// A track of `album` by `artist`, numbered `number`, at `relative`: a shorthand
    /// for the tests' most common call.
    pub fn at(fixture: &Fixture, relative: &str, key: u128, album: &str, number: u32) -> TrackRef {
        fixture.put(relative, key, &Meta::of("Artist", album, number))
    }
}

#[cfg(test)]
mod tests {
    use oxitide_core::{AlbumRef, ArtistRef, SourceError, TrackRef};

    use super::testing::{at, Fixture, Meta};
    use super::{
        forget_dangling, remove_source_rows, strict_plurality, Dangling, Item, SourceRows,
    };

    /// Five tracks of album `album`, numbered 1 to 5, at `Album/<n>.flac`.
    fn five_tracks(fixture: &Fixture, album: &str) {
        for number in 1_u32..=5 {
            at(
                fixture,
                &format!("{album}/{number}.flac"),
                u128::from(number),
                album,
                number,
            );
        }
    }

    /// Moves tracks `keys` (of the album of `album`'s files) to `album`.
    fn retag(fixture: &Fixture, keys: &[u32], album: &str) {
        for &number in keys {
            fixture.put(
                &format!("Old/{number}.flac"),
                u128::from(number),
                &Meta::of("Artist", album, number),
            );
        }
    }

    #[test]
    fn forget_dangling_removes_only_the_favorites_whose_item_is_gone() {
        let fixture = Fixture::new("dangling");
        // A track whose only file goes: its favorite is dangling.
        let gone_track = at(&fixture, "Solo/one.flac", 90, "Solo", 1);
        let kept_track = at(&fixture, "Kept/keep.flac", 91, "Kept", 1);
        fixture.favorite(Item::Track(gone_track)).expect("favorite");
        fixture
            .favorite(Item::Track(kept_track.clone()))
            .expect("favorite");
        fixture.remove("Solo/one.flac");

        // An album whose five files all go, and whose tracks found no other album:
        // its favorite is dangling.
        for number in 1_u32..=5 {
            at(
                &fixture,
                &format!("Gone/{number}.flac"),
                100 + u128::from(number),
                "Gone",
                number,
            );
        }
        fixture
            .favorite(Item::Album(fixture.album_of(101)))
            .expect("favorite");
        for number in 1_u32..=5 {
            fixture.remove(&format!("Gone/{number}.flac"));
        }

        // An album whose tracks now belong to another album: it is re-found, and kept.
        for number in 1_u32..=5 {
            at(
                &fixture,
                &format!("Before/{number}.flac"),
                200 + u128::from(number),
                "Before",
                number,
            );
        }
        let before = fixture.album_of(201);
        fixture.favorite(Item::Album(before)).expect("favorite");
        for number in 1_u32..=5 {
            fixture.put(
                &format!("After/{number}.flac"),
                200 + u128::from(number),
                &Meta::of("Artist", "After", number),
            );
        }
        for number in 1_u32..=5 {
            fixture.remove(&format!("Before/{number}.flac"));
        }
        let after = fixture.album_of(201);

        let outcome = forget_dangling(&fixture.store(), &fixture.index()).expect("the pass");
        assert_eq!(
            outcome,
            Dangling {
                refound: 1,
                favorites: 2,
                playlist_entries: 0
            }
        );
        let remaining: Vec<(String, String)> = fixture
            .rows()
            .into_iter()
            .map(|(kind, reference, _)| (kind, reference))
            .collect();
        assert_eq!(
            remaining,
            [
                ("album".to_owned(), after.as_str().to_owned()),
                ("track".to_owned(), kept_track.as_str().to_owned()),
            ],
            "the re-found album moved, the kept track stayed, the rest are gone"
        );
        assert_eq!(
            forget_dangling(&fixture.store(), &fixture.index()).expect("the pass"),
            Dangling::default(),
            "a second pass finds nothing more"
        );
    }

    #[test]
    fn forget_dangling_keeps_a_stale_album_whose_item_is_already_a_favorite() {
        let fixture = Fixture::new("dangling-blocked");
        for number in 1_u32..=5 {
            at(
                &fixture,
                &format!("Dup/{number}.flac"),
                300 + u128::from(number),
                "Dup",
                number,
            );
        }
        let stale = fixture.album_of(301);
        fixture
            .favorite(Item::Album(stale.clone()))
            .expect("favorite");
        for number in 1_u32..=5 {
            at(
                &fixture,
                &format!("Target/{number}.flac"),
                400 + u128::from(number),
                "Target",
                number,
            );
        }
        let target = fixture.album_of(401);
        fixture
            .favorite(Item::Album(target.clone()))
            .expect("favorite");

        // The Dup tracks now belong to Target too, and their Dup files are gone: the
        // stale favorite finds Target, which is already a favorite, so its move is
        // refused and its row stays.
        for number in 1_u32..=5 {
            fixture.put(
                &format!("Target/{number}-again.flac"),
                300 + u128::from(number),
                &Meta::of("Artist", "Target", number),
            );
        }
        for number in 1_u32..=5 {
            fixture.remove(&format!("Dup/{number}.flac"));
        }

        assert_eq!(
            forget_dangling(&fixture.store(), &fixture.index()).expect("the pass"),
            Dangling::default(),
            "nothing moved, and nothing is dangling"
        );
        let albums: Vec<String> = fixture
            .rows()
            .into_iter()
            .filter(|(kind, _, _)| kind == "album")
            .map(|(_, reference, _)| reference)
            .collect();
        assert!(
            albums.contains(&stale.as_str().to_owned()),
            "the stale row stays"
        );
        assert!(albums.contains(&target.as_str().to_owned()));
    }

    #[test]
    fn removing_a_source_deletes_only_its_favorites_and_playlist_entries() {
        let fixture = Fixture::new("remove-rows");
        let track = at(&fixture, "Solo/one.flac", 90, "Solo", 1);
        fixture.favorite(Item::Track(track)).expect("favorite");
        fixture.execute(
            "INSERT INTO favorites (kind, ref, added_at, anchors) VALUES ('track', 'tidal:5', 1, NULL);
             INSERT INTO playlists (id, name, created_at, updated_at) VALUES ('oxitide:p', 'p', 1, 1);
             INSERT INTO playlist_entries (playlist_id, position, track_ref, snapshot, added_at)
                 VALUES ('oxitide:p', 0, 'local:aaaa', '{}', 1),
                        ('oxitide:p', 1, 'tidal:9', '{}', 1);
             INSERT INTO tag_health_ignores (subject, kind, created_at)
                 VALUES ('local:balbum', 'missing_cover', 1),
                        ('beatles', 'near_duplicate_artist', 1);",
        );

        // Another source's removal leaves the Local ignores alone.
        let other = remove_source_rows(&fixture.store(), "jellyfin").expect("the rows");
        assert_eq!(other.ignores, 0);
        assert_eq!(fixture.ignore_count(), 2);

        let removed = remove_source_rows(&fixture.store(), "local").expect("the rows");
        assert_eq!(
            removed,
            SourceRows {
                favorites: 1,
                playlist_entries: 1,
                ignores: 2
            },
            "both ignores go, though one has no `local:` prefix"
        );
        assert_eq!(fixture.ignore_count(), 0);
        let remaining: Vec<(String, String)> = fixture
            .rows()
            .into_iter()
            .map(|(kind, reference, _)| (kind, reference))
            .collect();
        assert_eq!(
            remaining,
            [("track".to_owned(), "tidal:5".to_owned())],
            "the TIDAL favorite stays"
        );
    }

    #[test]
    fn a_track_favorite_is_stored_repeated_and_cleared() {
        let fixture = Fixture::new("track-round-trip");
        let track = TrackRef::parse("local:0000000000000000000000000000000a").unwrap();
        fixture.favorite(Item::Track(track.clone())).expect("set");
        fixture
            .favorite(Item::Track(track.clone()))
            .expect("a repeat is fine");
        assert_eq!(fixture.refs().tracks, vec![track.clone()]);
        assert_eq!(fixture.rows().len(), 1, "a repeat keeps one row");

        fixture
            .unfavorite(Item::Track(track.clone()))
            .expect("clear");
        assert!(fixture.refs().tracks.is_empty());
        assert!(fixture.rows().is_empty());
        fixture
            .unfavorite(Item::Track(track))
            .expect("clearing what is not set is fine");
    }

    #[test]
    fn a_track_is_stored_while_local_db_is_not_open() {
        let fixture = Fixture::new("track-without-catalog");
        let track = TrackRef::parse("local:000000000000000000000000000000ff").unwrap();
        fixture
            .without_catalog(Item::Track(track.clone()), true)
            .expect("a track needs no catalog");
        assert_eq!(fixture.stored_refs().tracks, vec![track]);
    }

    #[test]
    fn album_and_artist_adds_need_the_catalog_and_removes_do_not() {
        let fixture = Fixture::new("adds-need-catalog");
        five_tracks(&fixture, "Old");
        let album = fixture.album_of(1);
        let artist = fixture.artist_of(1);

        assert!(matches!(
            fixture.without_catalog(Item::Album(album.clone()), true),
            Err(SourceError::Unavailable(_))
        ));
        assert!(matches!(
            fixture.without_catalog(Item::Artist(artist.clone()), true),
            Err(SourceError::Unavailable(_))
        ));
        assert!(fixture.rows().is_empty(), "nothing is stored");

        fixture
            .favorite(Item::Album(album.clone()))
            .expect("with the catalog");
        fixture
            .without_catalog(Item::Album(album), false)
            .expect("a removal needs no catalog");
        assert!(fixture.rows().is_empty());

        let unknown = AlbumRef::parse("local:unknown-album").unwrap();
        assert!(matches!(
            fixture.favorite(Item::Album(unknown)),
            Err(SourceError::NotFound(_))
        ));
        let other = TrackRef::parse("tidal:1").unwrap();
        assert!(matches!(
            fixture.favorite(Item::Track(other)),
            Err(SourceError::Unsupported(_))
        ));
    }

    #[test]
    fn album_and_artist_favorites_store_their_first_five_anchors_in_album_order() {
        let fixture = Fixture::new("anchors");
        for number in 1..=7 {
            at(
                &fixture,
                &format!("Old/{number}.flac"),
                number,
                "Old",
                number as u32,
            );
        }
        at(&fixture, "Other/1.flac", 8, "Other", 1);
        let album = fixture.album_of(1);
        let artist = fixture.artist_of(1);

        fixture.favorite(Item::Album(album.clone())).expect("album");
        fixture
            .favorite(Item::Artist(artist.clone()))
            .expect("artist");

        let expected: Vec<String> = (1..=5)
            .map(|key| fixture.track(key).as_str().to_owned())
            .collect();
        assert_eq!(fixture.anchors_of("album", album.as_str()), expected);
        assert_eq!(fixture.anchors_of("artist", artist.as_str()), expected);
        assert_eq!(fixture.refs().albums, vec![album]);
        assert_eq!(fixture.refs().artists, vec![artist]);
    }

    #[test]
    fn album_and_artist_favorites_are_cleared_and_the_read_connection_sees_it() {
        let fixture = Fixture::new("set-and-clear");
        at(&fixture, "Old/1.flac", 1, "Old", 1);
        let album = fixture.album_of(1);
        let artist = fixture.artist_of(1);
        fixture.favorite(Item::Album(album.clone())).expect("album");
        fixture
            .favorite(Item::Artist(artist.clone()))
            .expect("artist");
        assert_eq!(fixture.rows().len(), 2, "one row per kind");
        assert_eq!(fixture.refs().albums, vec![album.clone()]);
        assert_eq!(fixture.refs().artists, vec![artist.clone()]);

        fixture
            .unfavorite(Item::Album(album))
            .expect("clear the album");
        fixture
            .unfavorite(Item::Artist(artist))
            .expect("clear the artist");
        assert!(
            fixture.rows().is_empty(),
            "the read connection sees both clears"
        );
        let refs = fixture.stored_refs();
        assert!(refs.albums.is_empty() && refs.artists.is_empty());
    }

    #[test]
    fn anchors_are_distinct_tracks_even_when_a_track_has_two_copies_on_the_album() {
        let fixture = Fixture::new("anchors-distinct");
        at(&fixture, "Old/1.flac", 1, "Old", 1);
        at(&fixture, "Old/1-copy.flac", 1, "Old", 1);
        at(&fixture, "Old/2.flac", 2, "Old", 2);
        at(&fixture, "Old/3.flac", 3, "Old", 3);
        let album = fixture.album_of(1);
        fixture.favorite(Item::Album(album.clone())).expect("album");

        let expected: Vec<String> = (1..=3)
            .map(|key| fixture.track(key).as_str().to_owned())
            .collect();
        assert_eq!(fixture.anchors_of("album", album.as_str()), expected);
    }

    #[test]
    fn a_stale_album_is_re_found_to_the_album_its_anchors_now_belong_to() {
        let fixture = Fixture::new("re-find-album");
        five_tracks(&fixture, "Old");
        let old = fixture.album_of(1);
        fixture.favorite(Item::Album(old.clone())).expect("album");
        let anchors_before = fixture.anchors_of("album", old.as_str());

        retag(&fixture, &[1, 2, 3, 4, 5], "New");
        let new = fixture.album_of(1);
        assert_ne!(new, old);

        assert_eq!(
            fixture.refs().albums,
            vec![new.clone()],
            "the favorite follows its tracks"
        );
        let albums: Vec<_> = fixture
            .rows()
            .into_iter()
            .filter(|(kind, _, _)| kind == "album")
            .collect();
        assert_eq!(
            albums.len(),
            1,
            "the row moved: it was not copied or deleted"
        );
        assert_eq!(albums[0].1, new.as_str());
        assert_eq!(fixture.anchors_of("album", new.as_str()), anchors_before);
        assert_eq!(
            fixture.stored_refs().albums,
            vec![new],
            "the move is stored"
        );
    }

    #[test]
    fn a_stale_artist_is_re_found_to_the_name_its_anchors_now_carry() {
        let fixture = Fixture::new("re-find-artist");
        for number in 1..=3 {
            fixture.put(
                &format!("Old/{number}.flac"),
                number,
                &Meta::of("Old Name", "Album", number as u32),
            );
        }
        let old = fixture.artist_of(1);
        fixture.favorite(Item::Artist(old.clone())).expect("artist");

        for number in 1..=3 {
            fixture.put(
                &format!("Old/{number}.flac"),
                number,
                &Meta::of("New Name", "Album", number as u32),
            );
        }
        let new = fixture.artist_of(1);
        assert_ne!(new, old);
        assert_eq!(fixture.refs().artists, vec![new]);
    }

    #[test]
    fn an_ambiguous_album_is_re_found_only_to_the_one_with_strictly_the_most_anchors() {
        let fixture = Fixture::new("re-find-majority");
        five_tracks(&fixture, "Old");
        let old = fixture.album_of(1);
        fixture.favorite(Item::Album(old)).expect("album");
        retag(&fixture, &[1, 2, 3], "B");
        retag(&fixture, &[4, 5], "C");

        let b = fixture.album_of(1);
        assert_eq!(fixture.refs().albums, vec![b], "three of five is the most");
    }

    #[test]
    fn a_tie_between_two_albums_leaves_the_stale_favorite_as_it_is() {
        let fixture = Fixture::new("re-find-tie");
        five_tracks(&fixture, "Old");
        let old = fixture.album_of(1);
        fixture.favorite(Item::Album(old.clone())).expect("album");
        // Every anchor leaves Old: two go to D, two to E and one to F.
        retag(&fixture, &[1, 2], "D");
        retag(&fixture, &[3, 4], "E");
        retag(&fixture, &[5], "F");

        assert_eq!(
            fixture.refs().albums,
            vec![old.clone()],
            "no answer, no move"
        );
        assert_eq!(fixture.rows().len(), 1);
        assert_eq!(fixture.stored_refs().albums, vec![old]);
    }

    #[test]
    fn a_favorite_with_no_anchor_left_keeps_its_row() {
        let fixture = Fixture::new("no-anchor");
        five_tracks(&fixture, "Old");
        let old = fixture.album_of(1);
        fixture.favorite(Item::Album(old.clone())).expect("album");
        for number in 1..=5 {
            fixture.remove(&format!("Old/{number}.flac"));
        }

        assert_eq!(fixture.refs().albums, vec![old]);
        assert_eq!(fixture.rows().len(), 1, "unavailable, not removed");
    }

    #[test]
    fn a_re_find_into_an_album_already_favorited_keeps_both_rows() {
        let fixture = Fixture::new("re-find-collision");
        five_tracks(&fixture, "Old");
        at(&fixture, "New/6.flac", 6, "New", 6);
        at(&fixture, "New/7.flac", 7, "New", 7);
        let old = fixture.album_of(1);
        let new = fixture.album_of(6);
        fixture.favorite(Item::Album(old.clone())).expect("old");
        fixture.favorite(Item::Album(new.clone())).expect("new");

        retag(&fixture, &[1, 2, 3, 4, 5], "New");
        let refs = fixture.refs();
        assert_eq!(refs.albums.len(), 2, "both favorites are still there");
        assert!(refs.albums.contains(&old), "the stale row is kept");
        assert!(refs.albums.contains(&new));
        assert_eq!(fixture.rows().len(), 2, "nothing was deleted or merged");
    }

    #[test]
    fn without_a_catalog_the_rows_are_answered_as_stored() {
        let fixture = Fixture::new("no-catalog-read");
        five_tracks(&fixture, "Old");
        let old = fixture.album_of(1);
        fixture.favorite(Item::Album(old.clone())).expect("album");
        retag(&fixture, &[1, 2, 3, 4, 5], "New");

        assert_eq!(fixture.stored_refs().albums, vec![old.clone()]);
        assert_eq!(fixture.refs().albums.len(), 1);
        assert_ne!(
            fixture.refs().albums,
            vec![old],
            "with the catalog it moves"
        );
    }

    #[test]
    fn a_row_that_does_not_parse_is_answered_without_anchors_and_never_rewritten() {
        let fixture = Fixture::new("damaged-rows");
        at(&fixture, "Old/1.flac", 1, "Old", 1);
        let album = fixture.album_of(1);
        fixture.favorite(Item::Album(album.clone())).expect("album");
        fixture.execute("UPDATE favorites SET anchors = 'not json' WHERE kind = 'album';");
        fixture.execute(
            "INSERT INTO favorites (kind, ref, added_at, anchors) VALUES ('track', 'local:', 0, NULL);",
        );
        let before = fixture.rows();

        let refs = fixture.refs();
        assert_eq!(refs.albums, vec![album], "the album is still a favorite");
        assert!(
            refs.tracks.is_empty(),
            "a ref that does not parse is left out"
        );
        assert_eq!(fixture.rows(), before, "nothing was rewritten");
    }

    #[test]
    fn a_local_favorite_refuses_another_sources_ref() {
        let fixture = Fixture::new("other-source");
        let album = AlbumRef::parse("tidal:7").unwrap();
        assert!(matches!(
            fixture.favorite(Item::Album(album)),
            Err(SourceError::Unsupported(_))
        ));
        let artist = ArtistRef::parse("tidal:7").unwrap();
        assert!(matches!(
            fixture.without_catalog(Item::Artist(artist), false),
            Err(SourceError::Unsupported(_))
        ));
    }

    #[test]
    fn the_re_find_picks_the_strict_plurality_only() {
        let votes =
            |items: &[&str]| -> Vec<String> { items.iter().map(|s| s.to_string()).collect() };
        assert_eq!(strict_plurality(&votes(&["a", "a", "b"])), Some("a"));
        assert_eq!(strict_plurality(&votes(&["a"])), Some("a"));
        assert_eq!(strict_plurality(&votes(&["a", "b"])), None);
        assert_eq!(strict_plurality(&votes(&["a", "a", "b", "b"])), None);
        assert_eq!(strict_plurality(&votes(&["a", "b", "b", "a", "c"])), None);
        assert_eq!(strict_plurality(&[]), None);
    }
}
