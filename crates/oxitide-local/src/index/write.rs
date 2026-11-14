//! The write path the scanner uses (V2-D8).
//!
//! A location is added as soon as its tags are read; it has no track, and so
//! no ref, until its audio key is attached. The same audio key in two files
//! becomes one track with two locations, each keeping its own tags and
//! credits (V2-D6).
//!
//! `local.db` must look the same whether it was scanned once or edited a
//! hundred times (V2-D31): every write also recomputes the display summary of
//! the albums, artists and art it touched, and deletes the rows that no
//! location refers to any more. The summary is a function of the current
//! locations, never of the order they arrived in: a name or title comes from
//! the lowest `(volume_id, root_path, relative_path)` location that has it, and
//! an album is a compilation if any of its locations says so.
//!
//! Every public method is one transaction: a scan burst batches its files into
//! one `add_locations` / `attach_audio_keys` call, and a failure rolls the whole
//! call back instead of leaving half a file indexed.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use oxitide_core::{ArtRef, TrackRef};
use rusqlite::{named_params, Params, Row, Transaction};

use super::{Error, Index};
use crate::audio_key::AudioKey;
use crate::tags::{self, FileTags};
use crate::volume::LibraryRoot;

/// A location's identity: its library root and its path inside that root.
///
/// The root is a volume identity plus the path within that volume (V2-D7), and
/// `relative_path` is forward-slash separated, so two scans of the same folder
/// produce the same key whatever drive letter or mount point the volume has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocationKey {
    pub root: LibraryRoot,
    /// Forward-slash separated, relative to the root, no leading separator.
    pub relative_path: String,
}

impl LocationKey {
    /// `<volume>/<root path>/<relative path>`, for messages.
    pub fn display(&self) -> String {
        let mut text = self.root.volume.to_string();
        for part in [
            self.root.path_in_volume.as_str(),
            self.relative_path.as_str(),
        ] {
            if !part.is_empty() {
                text.push('/');
                text.push_str(part);
            }
        }
        text
    }
}

/// A file whose tags have been read, about to be indexed.
#[derive(Debug, Clone)]
pub struct NewLocation {
    pub location: LocationKey,
    pub size: u64,
    /// Modification time in nanoseconds since the Unix epoch; see
    /// [`mtime_nanos`].
    pub mtime: i64,
    pub tags: FileTags,
    pub art: Option<LocationArt>,
}

/// One image of a location (V2-D30): the content-hash ref and where the bytes
/// are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocationArt {
    pub art: ArtRef,
    pub origin: ArtOrigin,
    /// Size of the encoded image in bytes.
    pub size: u64,
}

/// Where the image bytes live.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtOrigin {
    /// Inside the audio file's tag.
    Embedded,
    /// A `cover` / `folder` / `front` image beside the file.
    Folder,
}

impl ArtOrigin {
    fn as_str(self) -> &'static str {
        match self {
            ArtOrigin::Embedded => "embedded",
            ArtOrigin::Folder => "folder",
        }
    }

    pub(super) fn from_stored(value: &str) -> Option<Self> {
        match value {
            "embedded" => Some(ArtOrigin::Embedded),
            "folder" => Some(ArtOrigin::Folder),
            _ => None,
        }
    }
}

/// A location and the audio key that names its track.
#[derive(Debug, Clone)]
pub struct KeyedLocation {
    pub location: LocationKey,
    pub key: AudioKey,
    /// The tags the scanner read for this file, used for the track's format.
    pub tags: FileTags,
}

/// What "Forget missing" removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForgetReport {
    pub locations: usize,
    pub tracks: usize,
}

/// A modification time as nanoseconds since the Unix epoch (negative before
/// 1970), the form the index stores. Nanoseconds, because two scans can see
/// two versions of a file inside one second.
pub fn mtime_nanos(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(since) => i64::try_from(since.as_nanos()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_nanos()).map_or(i64::MIN, |nanos| -nanos),
    }
}

impl Index {
    /// Inserts or updates one location (one transaction).
    pub fn add_location(&self, file: NewLocation) -> Result<(), Error> {
        self.add_locations(vec![file])
    }

    /// Inserts or updates a burst of locations in one transaction. The scanner
    /// chooses the burst size; a typical scan chunk is tens of files, so a
    /// commit amortises the album/artist/art/FTS rows of every file in it.
    /// Any failure rolls the whole burst back.
    pub fn add_locations(&self, files: Vec<NewLocation>) -> Result<(), Error> {
        for file in &files {
            validate(&file.location)?;
        }
        self.writer()
            .submit(move |connection| {
                let transaction = connection.transaction()?;
                for file in &files {
                    add_location(&transaction, file)?;
                }
                transaction.commit()
            })
            .map_err(Error::from)
    }

    /// Attaches one audio key to an already-indexed location and returns the
    /// track ref (one transaction).
    pub fn attach_audio_key(&self, file: KeyedLocation) -> Result<TrackRef, Error> {
        let name = file.location.display();
        let mut tracks = self.attach_audio_keys(vec![file])?;
        tracks.pop().ok_or_else(|| Error::UnknownLocation(name))
    }

    /// Attaches audio keys to a burst of locations in one transaction and
    /// returns the track refs in input order. Same audio in two files of the
    /// burst joins one track. A missing location rolls the whole burst back
    /// and reports which one it was.
    pub fn attach_audio_keys(&self, files: Vec<KeyedLocation>) -> Result<Vec<TrackRef>, Error> {
        for file in &files {
            validate(&file.location)?;
        }
        let names: Vec<String> = files.iter().map(|file| file.location.display()).collect();
        let (tracks, missing) = self
            .writer()
            .submit(move |connection| {
                let transaction = connection.transaction()?;
                let mut tracks = Vec::with_capacity(files.len());
                let mut missing = None;
                for (index, file) in files.iter().enumerate() {
                    match attach(&transaction, file)? {
                        Some(track) => tracks.push(track),
                        None => {
                            missing = Some(index);
                            break;
                        }
                    }
                }
                if missing.is_some() {
                    // No commit: dropping the transaction rolls the burst back,
                    // so a caller that gets an error does not have half of it.
                    return Ok((Vec::new(), missing));
                }
                transaction.commit()?;
                Ok((tracks, missing))
            })
            .map_err(Error::from)?;
        match missing {
            Some(index) => Err(Error::UnknownLocation(names[index].clone())),
            None => Ok(tracks),
        }
    }

    /// Removes one location and, if it was its track's last location, the
    /// track. Returns whether a location was there.
    pub fn remove_location(&self, location: LocationKey) -> Result<bool, Error> {
        validate(&location)?;
        self.writer()
            .submit(move |connection| {
                let transaction = connection.transaction()?;
                let removed = remove(&transaction, &location)?;
                transaction.commit()?;
                Ok(removed)
            })
            .map_err(Error::from)
    }

    /// Marks every location of `root` available or unavailable (V2-D7). This
    /// hides and shows files but never deletes one; a root that comes back is
    /// available again.
    pub fn set_root_available(&self, root: &LibraryRoot, available: bool) -> Result<usize, Error> {
        let root = root.clone();
        self.writer()
            .submit(move |connection| {
                let transaction = connection.transaction()?;
                let changed = transaction.execute(
                    "UPDATE locations SET available = :available
                     WHERE volume_id = :volume_id AND root_path = :root_path",
                    named_params! {
                        ":available": available,
                        ":volume_id": root.volume.as_str(),
                        ":root_path": root.path_in_volume,
                    },
                )?;
                transaction.commit()?;
                Ok(changed)
            })
            .map_err(Error::from)
    }

    /// Marks one location unavailable or available again (V2-D35: a file that
    /// vanished at play time). Only the `available` flag of that row changes,
    /// and nothing derived from the locations reads it, so the rebuild
    /// invariant holds: the next scan of the root sets the flag back, or removes
    /// the row if the file is gone. Returns whether the location was indexed.
    pub fn set_location_available(
        &self,
        location: &LocationKey,
        available: bool,
    ) -> Result<bool, Error> {
        validate(location)?;
        let location = location.clone();
        self.writer()
            .submit(move |connection| {
                let transaction = connection.transaction()?;
                let changed = transaction.execute(
                    "UPDATE locations SET available = :available
                     WHERE volume_id = :volume_id AND root_path = :root_path
                       AND relative_path = :relative_path",
                    named_params! {
                        ":available": available,
                        ":volume_id": location.root.volume.as_str(),
                        ":root_path": location.root.path_in_volume,
                        ":relative_path": location.relative_path,
                    },
                )?;
                transaction.commit()?;
                Ok(changed > 0)
            })
            .map_err(Error::from)
    }

    /// Removes every unavailable location and every track left without one
    /// (V2-D7's explicit "Forget missing tracks"). Nothing available is
    /// touched.
    pub fn forget_missing(&self) -> Result<ForgetReport, Error> {
        self.writer()
            .submit(|connection| {
                let transaction = connection.transaction()?;
                let report = forget_missing(&transaction)?;
                transaction.commit()?;
                Ok(report)
            })
            .map_err(Error::from)
    }
}

fn validate(location: &LocationKey) -> Result<(), Error> {
    if is_relative_path(&location.relative_path) {
        Ok(())
    } else {
        Err(Error::InvalidPath(location.relative_path.clone()))
    }
}

/// Forward slashes, no empty or climbing component.
fn is_relative_path(path: &str) -> bool {
    if path.is_empty() || path.starts_with('/') || path.ends_with('/') || path.contains("//") {
        return false;
    }
    path.split('/')
        .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// The folder part of `relative_path`: everything before the last `/`, and the
/// empty string for a file directly in the root.
///
/// This is the album grouping key when a file has no album artist
/// (`tags::album_key`). It deliberately excludes the volume and the root path,
/// so moving a whole library to another drive keeps every folder-keyed album
/// id. Case is kept: two differently-cased folders are two folders, which keeps
/// a case-sensitive filesystem's albums apart.
fn folder_key(relative_path: &str) -> &str {
    relative_path
        .rsplit_once('/')
        .map_or("", |(folder, _file)| folder)
}

/// Runs a statement through the connection's prepared-statement cache: a scan
/// burst executes the same statements once per file.
fn run(
    connection: &rusqlite::Connection,
    sql: &str,
    params: impl Params,
) -> rusqlite::Result<usize> {
    connection.prepare_cached(sql)?.execute(params)
}

/// [`run`] for a query that yields at most one row.
fn fetch<T>(
    connection: &rusqlite::Connection,
    sql: &str,
    params: impl Params,
    f: impl FnOnce(&Row<'_>) -> rusqlite::Result<T>,
) -> rusqlite::Result<Option<T>> {
    use rusqlite::OptionalExtension;
    connection
        .prepare_cached(sql)?
        .query_row(params, f)
        .optional()
}

/// Inserts or updates one location inside an open transaction.
fn add_location(transaction: &Transaction<'_>, file: &NewLocation) -> rusqlite::Result<()> {
    let album_id = album_id(file);
    let art_id = file.art.as_ref().map(|art| art.art.id());
    let old = find_location(transaction, &file.location)?;
    let old_album = old.as_ref().and_then(|old| old.album_id.clone());
    let old_art = old.as_ref().and_then(|old| old.art_id.clone());
    let old_artists = match &old {
        Some(old) => location_artist_ids(transaction, old.id)?,
        None => Vec::new(),
    };

    if let Some(album_id) = album_id.as_deref() {
        run(
            transaction,
            "INSERT INTO albums (id, title, album_artist, compilation)
             VALUES (:id, '', NULL, 0)
             ON CONFLICT(id) DO NOTHING",
            named_params! { ":id": album_id },
        )?;
    }
    if let Some(art) = &file.art {
        run(
            transaction,
            "INSERT INTO art (id, origin, size) VALUES (:id, :origin, :size)
             ON CONFLICT(id) DO NOTHING",
            named_params! {
                ":id": art.art.id(),
                ":origin": art.origin.as_str(),
                ":size": i64::try_from(art.size).unwrap_or(i64::MAX),
            },
        )?;
    }

    let genre = genre_text(&file.tags);
    let replay_gain = &file.tags.replay_gain;
    run(
        transaction,
        "INSERT INTO locations (
             volume_id, root_path, relative_path, size, mtime, available,
             title, artist, album_id, album_title, album_artist, compilation,
             track_number, track_total, disc_number, disc_total, year, genre,
             replay_gain_track_db, replay_gain_track_peak, replay_gain_album_db,
             replay_gain_album_peak, explicit, has_lyrics, art_id, art_origin)
         VALUES (
             :volume_id, :root_path, :relative_path, :size, :mtime, 1,
             :title, :artist, :album_id, :album_title, :album_artist, :compilation,
             :track_number, :track_total, :disc_number, :disc_total, :year, :genre,
             :track_gain, :track_peak, :album_gain, :album_peak, :explicit,
             :has_lyrics, :art_id, :art_origin)
         ON CONFLICT(volume_id, root_path, relative_path) DO UPDATE SET
             size = excluded.size,
             mtime = excluded.mtime,
             available = 1,
             title = excluded.title,
             artist = excluded.artist,
             album_id = excluded.album_id,
             album_title = excluded.album_title,
             album_artist = excluded.album_artist,
             compilation = excluded.compilation,
             track_number = excluded.track_number,
             track_total = excluded.track_total,
             disc_number = excluded.disc_number,
             disc_total = excluded.disc_total,
             year = excluded.year,
             genre = excluded.genre,
             replay_gain_track_db = excluded.replay_gain_track_db,
             replay_gain_track_peak = excluded.replay_gain_track_peak,
             replay_gain_album_db = excluded.replay_gain_album_db,
             replay_gain_album_peak = excluded.replay_gain_album_peak,
             explicit = excluded.explicit,
             has_lyrics = excluded.has_lyrics,
             art_id = excluded.art_id,
             art_origin = excluded.art_origin",
        named_params! {
            ":volume_id": file.location.root.volume.as_str(),
            ":root_path": file.location.root.path_in_volume,
            ":relative_path": file.location.relative_path,
            ":size": i64::try_from(file.size).unwrap_or(i64::MAX),
            ":mtime": file.mtime,
            ":title": file.tags.title,
            ":artist": file.tags.artist,
            ":album_id": album_id,
            ":album_title": file.tags.album,
            ":album_artist": file.tags.album_artist,
            ":compilation": file.tags.is_compilation(),
            ":track_number": file.tags.track_number,
            ":track_total": file.tags.track_total,
            ":disc_number": file.tags.disc_number,
            ":disc_total": file.tags.disc_total,
            ":year": file.tags.year,
            ":genre": genre,
            ":track_gain": replay_gain.track_gain_db,
            ":track_peak": replay_gain.track_peak,
            ":album_gain": replay_gain.album_gain_db,
            ":album_peak": replay_gain.album_peak,
            ":explicit": file.tags.explicit,
            ":has_lyrics": file.tags.has_lyrics,
            ":art_id": art_id,
            ":art_origin": file.art.as_ref().map(|art| art.origin.as_str()),
        },
    )?;

    let Some(location_id) = fetch(
        transaction,
        "SELECT id FROM locations
         WHERE volume_id = :volume_id AND root_path = :root_path
           AND relative_path = :relative_path",
        named_params! {
            ":volume_id": file.location.root.volume.as_str(),
            ":root_path": file.location.root.path_in_volume,
            ":relative_path": file.location.relative_path,
        },
        |row| row.get(0),
    )?
    else {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    };
    let new_artists = set_location_artists(transaction, location_id, &file.location, &file.tags)?;
    write_search_row(transaction, location_id, &file.tags)?;

    for id in option_refs(&[old_album.as_deref(), album_id.as_deref()]) {
        refresh_album(transaction, id)?;
        drop_orphan_album(transaction, id)?;
    }
    for id in option_refs(&[old_art.as_deref(), art_id]) {
        refresh_art(transaction, id)?;
        drop_orphan_art(transaction, id)?;
    }
    let mut artists = old_artists;
    artists.extend(new_artists);
    artists.sort();
    artists.dedup();
    for id in &artists {
        refresh_artist(transaction, id)?;
        drop_orphan_artist(transaction, id)?;
    }
    Ok(())
}

/// The ids of `values` that are present, in order.
fn option_refs<'a>(values: &[Option<&'a str>]) -> Vec<&'a str> {
    values.iter().flatten().copied().collect()
}

/// The album row id implied by a file's tags, or `None` when it has no album
/// title (V2-D29). The folder part of the path is the key when the file has no
/// album artist.
fn album_id(file: &NewLocation) -> Option<String> {
    let folder = folder_key(&file.location.relative_path);
    file.tags
        .album_key(folder)
        .map(|key| tags::album_ref(&key).id().to_owned())
}

/// Genres joined with `"; "`. `FileTags` splits on `;`, so a stored genre
/// never contains one and the text splits back losslessly.
fn genre_text(tags: &FileTags) -> Option<String> {
    (!tags.genres.is_empty()).then(|| tags.genres.join("; "))
}

fn write_search_row(
    transaction: &Transaction<'_>,
    location_id: i64,
    tags: &FileTags,
) -> rusqlite::Result<()> {
    run(
        transaction,
        "DELETE FROM locations_fts WHERE rowid = :id",
        [location_id],
    )?;
    run(
        transaction,
        "INSERT INTO locations_fts (rowid, title, artists, album)
         VALUES (:id, :title, :artists, :album)",
        named_params! {
            ":id": location_id,
            ":title": tags.title.as_deref().unwrap_or_default(),
            ":artists": tags.artist.as_deref().unwrap_or_default(),
            ":album": tags.album.as_deref().unwrap_or_default(),
        },
    )?;
    Ok(())
}

/// Replaces a location's credits (V2-D29): every split track artist with its
/// paired MusicBrainz id, and the album artist when the file has one. Returns
/// the artist ids the location now credits.
fn set_location_artists(
    transaction: &Transaction<'_>,
    location_id: i64,
    location: &LocationKey,
    tags: &FileTags,
) -> rusqlite::Result<Vec<String>> {
    run(
        transaction,
        "DELETE FROM location_artists WHERE location_id = :id",
        [location_id],
    )?;
    let mut ids = Vec::new();
    for (position, name) in tags.artists.iter().enumerate() {
        let Some(key) = tags::artist_key(name, tags.artist_mbid(position)) else {
            continue;
        };
        let artist = tags::artist_ref(&key);
        credit(
            transaction,
            location_id,
            location,
            artist.id(),
            "artist",
            i64::try_from(position).unwrap_or(i64::MAX),
            name,
        )?;
        ids.push(artist.id().to_owned());
    }
    if let Some(name) = tags.album_artist.as_deref() {
        if let Some(key) = tags::artist_key(name, tags.musicbrainz_album_artist_id.as_deref()) {
            let artist = tags::artist_ref(&key);
            credit(
                transaction,
                location_id,
                location,
                artist.id(),
                "album_artist",
                0,
                name,
            )?;
            ids.push(artist.id().to_owned());
        }
    }
    Ok(ids)
}

fn credit(
    transaction: &Transaction<'_>,
    location_id: i64,
    location: &LocationKey,
    artist_id: &str,
    role: &str,
    position: i64,
    name: &str,
) -> rusqlite::Result<()> {
    run(
        transaction,
        "INSERT INTO artists (id, name) VALUES (:id, :name)
         ON CONFLICT(id) DO NOTHING",
        named_params! {
            ":id": artist_id,
            ":name": name,
        },
    )?;
    // The location key is copied into the credit row so the display-name query
    // below is index-ordered instead of sorting one artist's whole credit list
    // on every write.
    run(
        transaction,
        "INSERT INTO location_artists (
             location_id, artist_id, role, position, name,
             volume_id, root_path, relative_path)
         VALUES (
             :location, :artist, :role, :position, :name,
             :volume_id, :root_path, :relative_path)
         ON CONFLICT(location_id, artist_id, role) DO UPDATE SET
             position = excluded.position, name = excluded.name",
        named_params! {
            ":location": location_id,
            ":artist": artist_id,
            ":role": role,
            ":position": position,
            ":name": name,
            ":volume_id": location.root.volume.as_str(),
            ":root_path": location.root.path_in_volume,
            ":relative_path": location.relative_path,
        },
    )?;
    Ok(())
}

fn location_artist_ids(
    transaction: &Transaction<'_>,
    location_id: i64,
) -> rusqlite::Result<Vec<String>> {
    let mut statement = transaction.prepare_cached(
        "SELECT DISTINCT artist_id FROM location_artists
         WHERE location_id = :id ORDER BY artist_id",
    )?;
    let rows = statement.query_map(named_params! { ":id": location_id }, |row| row.get(0))?;
    rows.collect()
}

/// Recomputes an album's display summary from its current locations: the title
/// and album artist of the lowest `(volume_id, root_path, relative_path)`
/// location, and a compilation if any location says so. Called after the
/// location that changed has been written.
fn refresh_album(transaction: &Transaction<'_>, album_id: &str) -> rusqlite::Result<()> {
    run(
        transaction,
        "UPDATE albums SET
             title = COALESCE((
                 SELECT l.album_title FROM locations l
                 WHERE l.album_id = albums.id
                 ORDER BY l.volume_id, l.root_path, l.relative_path
                 LIMIT 1), ''),
             album_artist = (
                 SELECT l.album_artist FROM locations l
                 WHERE l.album_id = albums.id
                 ORDER BY l.volume_id, l.root_path, l.relative_path
                 LIMIT 1),
             compilation = EXISTS (
                 SELECT 1 FROM locations l
                 WHERE l.album_id = albums.id AND l.compilation = 1)
         WHERE id = :id",
        named_params! { ":id": album_id },
    )?;
    Ok(())
}

fn drop_orphan_album(transaction: &Transaction<'_>, album_id: &str) -> rusqlite::Result<()> {
    run(
        transaction,
        "DELETE FROM albums WHERE id = :id
         AND NOT EXISTS (SELECT 1 FROM locations WHERE locations.album_id = albums.id)",
        named_params! { ":id": album_id },
    )?;
    Ok(())
}

/// Recomputes an artist's display name from the current credits: the name used
/// by the lowest `(volume_id, root_path, relative_path)` location that credits
/// it. Called after the location that changed has been written.
fn refresh_artist(transaction: &Transaction<'_>, artist_id: &str) -> rusqlite::Result<()> {
    run(
        transaction,
        "UPDATE artists SET name = (
             SELECT name FROM location_artists
             WHERE artist_id = artists.id
             ORDER BY volume_id, root_path, relative_path, role, position
             LIMIT 1)
         WHERE id = :id
           AND EXISTS (SELECT 1 FROM location_artists WHERE artist_id = artists.id)",
        named_params! { ":id": artist_id },
    )?;
    Ok(())
}

fn drop_orphan_artist(transaction: &Transaction<'_>, artist_id: &str) -> rusqlite::Result<()> {
    run(
        transaction,
        "DELETE FROM artists WHERE id = :id
         AND NOT EXISTS (
             SELECT 1 FROM location_artists WHERE location_artists.artist_id = artists.id)",
        named_params! { ":id": artist_id },
    )?;
    Ok(())
}

/// Recomputes where an image's bytes live from its current locations, using the
/// same lowest-location rule. The size is a property of the content hash, so it
/// never changes.
fn refresh_art(transaction: &Transaction<'_>, art_id: &str) -> rusqlite::Result<()> {
    run(
        transaction,
        "UPDATE art SET origin = COALESCE((
             SELECT l.art_origin FROM locations l
             WHERE l.art_id = art.id
             ORDER BY l.volume_id, l.root_path, l.relative_path
             LIMIT 1), 'embedded')
         WHERE id = :id",
        named_params! { ":id": art_id },
    )?;
    Ok(())
}

fn drop_orphan_art(transaction: &Transaction<'_>, art_id: &str) -> rusqlite::Result<()> {
    run(
        transaction,
        "DELETE FROM art WHERE id = :id
         AND NOT EXISTS (SELECT 1 FROM locations WHERE locations.art_id = art.id)",
        named_params! { ":id": art_id },
    )?;
    Ok(())
}

/// What a location lookup needs.
struct FoundLocation {
    id: i64,
    track_id: Option<String>,
    album_id: Option<String>,
    art_id: Option<String>,
}

fn find_location(
    transaction: &Transaction<'_>,
    location: &LocationKey,
) -> rusqlite::Result<Option<FoundLocation>> {
    fetch(
        transaction,
        "SELECT id, track_id, album_id, art_id FROM locations
         WHERE volume_id = :volume_id AND root_path = :root_path
           AND relative_path = :relative_path",
        named_params! {
            ":volume_id": location.root.volume.as_str(),
            ":root_path": location.root.path_in_volume,
            ":relative_path": location.relative_path,
        },
        |row| {
            Ok(FoundLocation {
                id: row.get(0)?,
                track_id: row.get(1)?,
                album_id: row.get(2)?,
                art_id: row.get(3)?,
            })
        },
    )
}

/// Creates the track for `keyed` or joins the existing one, then points the
/// location at it. `None` when the location is not indexed.
fn attach(
    transaction: &Transaction<'_>,
    keyed: &KeyedLocation,
) -> rusqlite::Result<Option<TrackRef>> {
    let Some(location) = find_location(transaction, &keyed.location)? else {
        return Ok(None);
    };
    let track_id = keyed.key.id();
    let track_ref = keyed.key.track_ref();

    if location.track_id.as_deref() != Some(track_id.as_str()) {
        // A different key for this path: the file was re-encoded. Detach it
        // from the old track, which may now have no locations left.
        if let Some(old_track) = location.track_id.as_deref() {
            run(
                transaction,
                "UPDATE locations SET track_id = NULL WHERE id = :id",
                [location.id],
            )?;
            prune_track(transaction, old_track)?;
        }
        let exists: bool = fetch(
            transaction,
            "SELECT EXISTS (SELECT 1 FROM tracks WHERE id = :id)",
            named_params! { ":id": track_id },
            |row| row.get(0),
        )?
        .unwrap_or(false);
        if !exists {
            run(
                transaction,
                "INSERT INTO tracks (
                     id, codec, sample_rate, bit_depth, channels, bitrate_kbps, duration_ms)
                 VALUES (
                     :id, :codec, :sample_rate, :bit_depth, :channels, :bitrate_kbps,
                     :duration_ms)",
                named_params! {
                    ":id": track_id,
                    ":codec": keyed.tags.format.codec,
                    ":sample_rate": keyed.tags.format.sample_rate,
                    ":bit_depth": keyed.tags.format.bit_depth,
                    ":channels": keyed.tags.format.channels,
                    ":bitrate_kbps": keyed.tags.format.bitrate_kbps,
                    ":duration_ms": duration_millis(keyed.tags.duration),
                },
            )?;
        }
        run(
            transaction,
            "UPDATE locations SET track_id = :track_id WHERE id = :id",
            named_params! {
                ":track_id": track_id,
                ":id": location.id,
            },
        )?;
        refresh_primary(transaction, &track_id)?;
    } else {
        // Same track. Keep the format current (a tag edit can also change the
        // reported duration).
        run(
            transaction,
            "UPDATE tracks SET
                 codec = :codec, sample_rate = :sample_rate, bit_depth = :bit_depth,
                 channels = :channels, bitrate_kbps = :bitrate_kbps,
                 duration_ms = :duration_ms
             WHERE id = :id",
            named_params! {
                ":id": track_id,
                ":codec": keyed.tags.format.codec,
                ":sample_rate": keyed.tags.format.sample_rate,
                ":bit_depth": keyed.tags.format.bit_depth,
                ":channels": keyed.tags.format.channels,
                ":bitrate_kbps": keyed.tags.format.bitrate_kbps,
                ":duration_ms": duration_millis(keyed.tags.duration),
            },
        )?;
    }
    Ok(Some(track_ref))
}

fn duration_millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

/// The primary location is the first copy in `(volume_id, root_path,
/// relative_path)` order. That is independent of scan history, so a rebuilt
/// index picks the same copy (V2-D6's "first found", made deterministic).
fn refresh_primary(transaction: &Transaction<'_>, track_id: &str) -> rusqlite::Result<()> {
    run(
        transaction,
        "UPDATE tracks SET primary_location = (
             SELECT l.id FROM locations l
             WHERE l.track_id = tracks.id
             ORDER BY l.volume_id, l.root_path, l.relative_path
             LIMIT 1)
         WHERE id = :id",
        named_params! { ":id": track_id },
    )?;
    Ok(())
}

fn remove(transaction: &Transaction<'_>, location: &LocationKey) -> rusqlite::Result<bool> {
    let Some(found) = find_location(transaction, location)? else {
        return Ok(false);
    };
    let artists = location_artist_ids(transaction, found.id)?;
    run(
        transaction,
        "DELETE FROM locations_fts WHERE rowid = :id",
        [found.id],
    )?;
    run(
        transaction,
        "DELETE FROM locations WHERE id = :id",
        [found.id],
    )?;
    if let Some(track_id) = found.track_id {
        prune_track(transaction, &track_id)?;
    }

    for id in option_refs(&[found.album_id.as_deref()]) {
        refresh_album(transaction, id)?;
        drop_orphan_album(transaction, id)?;
    }
    for id in option_refs(&[found.art_id.as_deref()]) {
        refresh_art(transaction, id)?;
        drop_orphan_art(transaction, id)?;
    }
    for id in &artists {
        refresh_artist(transaction, id)?;
        drop_orphan_artist(transaction, id)?;
    }
    Ok(true)
}

/// Drops a track left with no locations, or picks its primary again after one
/// of its locations was removed.
fn prune_track(transaction: &Transaction<'_>, track_id: &str) -> rusqlite::Result<()> {
    let remaining: bool = fetch(
        transaction,
        "SELECT EXISTS (SELECT 1 FROM locations WHERE track_id = :id)",
        named_params! { ":id": track_id },
        |row| row.get(0),
    )?
    .unwrap_or(false);
    if !remaining {
        run(
            transaction,
            "DELETE FROM analysis WHERE track_id = :id",
            [track_id],
        )?;
        run(transaction, "DELETE FROM tracks WHERE id = :id", [track_id])?;
        return Ok(());
    }
    refresh_primary(transaction, track_id)
}

/// "Forget missing" in one transaction: stage the affected ids in temporary
/// tables (so the work is scoped to the removed locations, not a full sweep per
/// file), delete them, then recompute the surviving summary rows and drop the
/// orphans.
fn forget_missing(transaction: &Transaction<'_>) -> rusqlite::Result<ForgetReport> {
    transaction.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS _forget_albums (id TEXT PRIMARY KEY);
         CREATE TEMP TABLE IF NOT EXISTS _forget_artists (id TEXT PRIMARY KEY);
         CREATE TEMP TABLE IF NOT EXISTS _forget_art (id TEXT PRIMARY KEY);
         CREATE TEMP TABLE IF NOT EXISTS _forget_tracks (id TEXT PRIMARY KEY);
         DELETE FROM _forget_albums;
         DELETE FROM _forget_artists;
         DELETE FROM _forget_art;
         DELETE FROM _forget_tracks;
         INSERT OR IGNORE INTO _forget_albums
             SELECT DISTINCT album_id FROM locations
             WHERE available = 0 AND album_id IS NOT NULL;
         INSERT OR IGNORE INTO _forget_art
             SELECT DISTINCT art_id FROM locations
             WHERE available = 0 AND art_id IS NOT NULL;
         INSERT OR IGNORE INTO _forget_tracks
             SELECT DISTINCT track_id FROM locations
             WHERE available = 0 AND track_id IS NOT NULL;
         INSERT OR IGNORE INTO _forget_artists
             SELECT DISTINCT la.artist_id FROM location_artists la
             JOIN locations l ON l.id = la.location_id
             WHERE l.available = 0;",
    )?;

    run(
        transaction,
        "DELETE FROM locations_fts
         WHERE rowid IN (SELECT id FROM locations WHERE available = 0)",
        [],
    )?;
    let locations = run(transaction, "DELETE FROM locations WHERE available = 0", [])?;

    transaction.execute_batch(
        "UPDATE tracks SET primary_location = (
             SELECT l.id FROM locations l
             WHERE l.track_id = tracks.id
             ORDER BY l.volume_id, l.root_path, l.relative_path
             LIMIT 1)
         WHERE id IN (SELECT id FROM _forget_tracks);

         UPDATE albums SET
             title = COALESCE((
                 SELECT l.album_title FROM locations l
                 WHERE l.album_id = albums.id
                 ORDER BY l.volume_id, l.root_path, l.relative_path
                 LIMIT 1), ''),
             album_artist = (
                 SELECT l.album_artist FROM locations l
                 WHERE l.album_id = albums.id
                 ORDER BY l.volume_id, l.root_path, l.relative_path
                 LIMIT 1),
             compilation = EXISTS (
                 SELECT 1 FROM locations l
                 WHERE l.album_id = albums.id AND l.compilation = 1)
         WHERE id IN (SELECT id FROM _forget_albums);

         UPDATE artists SET name = (
             SELECT name FROM location_artists
             WHERE artist_id = artists.id
             ORDER BY volume_id, root_path, relative_path, role, position
             LIMIT 1)
         WHERE id IN (SELECT id FROM _forget_artists)
           AND EXISTS (SELECT 1 FROM location_artists WHERE artist_id = artists.id);

         UPDATE art SET origin = COALESCE((
             SELECT l.art_origin FROM locations l
             WHERE l.art_id = art.id
             ORDER BY l.volume_id, l.root_path, l.relative_path
             LIMIT 1), 'embedded')
         WHERE id IN (SELECT id FROM _forget_art);

         DELETE FROM albums WHERE id IN (SELECT id FROM _forget_albums)
           AND NOT EXISTS (
               SELECT 1 FROM locations WHERE locations.album_id = albums.id);
         DELETE FROM artists WHERE id IN (SELECT id FROM _forget_artists)
           AND NOT EXISTS (
               SELECT 1 FROM location_artists
               WHERE location_artists.artist_id = artists.id);
         DELETE FROM art WHERE id IN (SELECT id FROM _forget_art)
           AND NOT EXISTS (
               SELECT 1 FROM locations WHERE locations.art_id = art.id);",
    )?;

    let tracks = run(
        transaction,
        "DELETE FROM tracks WHERE id IN (SELECT id FROM _forget_tracks)
         AND NOT EXISTS (
             SELECT 1 FROM locations WHERE locations.track_id = tracks.id)",
        [],
    )?;
    Ok(ForgetReport { locations, tracks })
}
