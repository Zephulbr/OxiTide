//! Reads over the Local index: a track with its locations, an album's
//! locations, the unchanged-file check and row counts.
//!
//! These are the reads the write path's tests need; library browsing and
//! search get their own queries in a later task.

use std::time::Duration;

use std::collections::BTreeSet;
use std::path::Path;

use oxitide_core::{
    AlbumDetail, AlbumQuery, AlbumRef, AlbumSort, AlbumSummary, ArtRef, ArtistDetail, ArtistLink,
    ArtistQuery, ArtistRef, ArtistSort, ArtistSummary, AudioFormat, GenreHit, Page, Paged, Ref,
    RefKind, ReplayGain, SearchHits, SortDirection, TrackQuery, TrackRef, TrackSort, TrackSummary,
};
use rusqlite::{named_params, types::Type, Connection, OptionalExtension, Row, ToSql};

use super::closest::closest;
use super::genres::{has_genre, ArtistRow, Genres};
use super::write::{ArtOrigin, LocationKey};
use super::{Error, Index};
use crate::audio_key::LOCAL_SOURCE_KEY;
use crate::volume::{LibraryRoot, VolumeId};

/// The two artist credits a location can carry (V2-D29, V2-D41): the track
/// artists, and the album artist the file was tagged with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtistRole {
    Artist,
    AlbumArtist,
}

impl ArtistRole {
    fn as_str(self) -> &'static str {
        match self {
            ArtistRole::Artist => "artist",
            ArtistRole::AlbumArtist => "album_artist",
        }
    }
}

/// One file as the index knows it: where it is, its state, and the tags that
/// belong to that file (V2-D6).
#[derive(Debug, Clone, PartialEq)]
pub struct LocalLocation {
    pub root: LibraryRoot,
    pub relative_path: String,
    /// The track this file carries; `None` while it is still indexing
    /// (V2-D8).
    pub track: Option<TrackRef>,
    pub size: u64,
    pub mtime: i64,
    /// Whether the file's root was available at the last scan (V2-D7).
    pub available: bool,
    /// The track's primary location: the copy playback prefers.
    pub primary: bool,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<AlbumRef>,
    /// The album title as this file's tags spell it (the album row's title is
    /// the one from the lowest location).
    pub album_title: Option<String>,
    pub album_artist: Option<String>,
    /// Whether this file marks its album as a compilation.
    pub compilation: bool,
    pub track_number: Option<u32>,
    pub track_total: Option<u32>,
    pub disc_number: Option<u32>,
    pub disc_total: Option<u32>,
    pub year: Option<u32>,
    /// The file's genres, split back from the stored text.
    pub genres: Vec<String>,
    pub replay_gain: ReplayGain,
    pub explicit: Option<bool>,
    pub has_lyrics: bool,
    pub art: Option<ArtRef>,
    /// Where this file's image bytes are (embedded or a folder image).
    pub art_origin: Option<ArtOrigin>,
}

/// A track: its content-derived identity and the files that carry it.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalTrack {
    pub track: TrackRef,
    pub format: AudioFormat,
    pub duration: Duration,
    /// Primary first, then the other available locations.
    pub locations: Vec<LocalLocation>,
}

/// A location whose size and modification time have not changed since it was
/// indexed (V2-D8), so the scanner can skip its tags and audio key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExistingFile {
    /// `None` while the file is still indexing (no audio key yet).
    pub track: Option<TrackRef>,
    pub available: bool,
    /// The location has its added time (`added_at`); a row from before that column is
    /// filled by the scan without reading the file again (M6 T44).
    pub has_added_time: bool,
    /// The id part of the location's album ref; `None` when it has no album title.
    pub album: Option<String>,
    /// Where the location's art came from; `None` when it has none.
    pub art_origin: Option<ArtOrigin>,
}

/// The rules a root's files were indexed under (`root_scan`): when the scan's own differ,
/// it applies them again to the files that did not change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanRules {
    /// V2-D30's folder-image setting.
    pub prefer_folder_art: bool,
    /// `tags::READER_VERSION`.
    pub tag_reader: u32,
}

/// One location of a root as the scanner lists the root's files: where it is
/// and whether the last scan found it (V2-D7). The scanner reads this once per
/// root to find the files that are gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedPath {
    pub relative_path: String,
    pub available: bool,
}

/// Rows per table, plus the indexing locations (`locations` with no track).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub tracks: u64,
    pub locations: u64,
    pub indexing: u64,
    pub albums: u64,
    pub artists: u64,
    pub location_artists: u64,
    pub art: u64,
    pub analysis: u64,
    pub search: u64,
}

impl Index {
    /// The track with `track` and its locations, primary first and then the
    /// available ones. `None` for a track the index does not know (or a ref
    /// from another source). Reads on the playback connection, so the engine's
    /// resolver never waits behind a library query.
    pub fn track(&self, track: &TrackRef) -> Result<Option<LocalTrack>, Error> {
        if track.source() != LOCAL_SOURCE_KEY {
            return Ok(None);
        }
        let connection = self.playback();
        let row = connection
            .query_row(
                "SELECT codec, sample_rate, bit_depth, channels, bitrate_kbps, duration_ms
                 FROM tracks WHERE id = :id",
                named_params! { ":id": track.id() },
                |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, Option<u32>>(1)?,
                        row.get::<_, Option<u32>>(2)?,
                        row.get::<_, Option<u8>>(3)?,
                        row.get::<_, Option<u32>>(4)?,
                        row.get::<_, Option<i64>>(5)?,
                    ))
                },
            )
            .optional()?;
        let Some((codec, sample_rate, bit_depth, channels, bitrate_kbps, duration_ms)) = row else {
            return Ok(None);
        };
        let mut statement = connection.prepare(
            "SELECT l.volume_id, l.root_path, l.relative_path, l.size, l.mtime,
                    l.available, COALESCE(t.primary_location = l.id, 0), l.title,
                    l.artist, l.album_id, l.album_artist, l.track_number,
                    l.track_total, l.disc_number, l.disc_total, l.year, l.genre,
                    l.replay_gain_track_db, l.replay_gain_track_peak,
                    l.replay_gain_album_db, l.replay_gain_album_peak, l.explicit,
                    l.has_lyrics, l.art_id, l.track_id, l.album_title,
                    l.compilation, l.art_origin
             FROM locations l LEFT JOIN tracks t ON t.id = l.track_id
             WHERE l.track_id = :id
               AND (l.available = 1 OR l.id = t.primary_location)
             ORDER BY (l.id = t.primary_location) DESC, l.available DESC, l.id",
        )?;
        let locations = statement
            .query_map(named_params! { ":id": track.id() }, location_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Some(LocalTrack {
            track: track.clone(),
            format: AudioFormat {
                codec,
                sample_rate,
                bit_depth,
                channels,
                bitrate_kbps,
            },
            duration: duration_from_millis(duration_ms),
            locations,
        }))
    }

    /// An album's locations in playing order: disc, then track, then row
    /// order. The same audio on an album and on a compilation appears in both
    /// lists, with its own tags in each (V2-D6).
    pub fn album_locations(&self, album: &AlbumRef) -> Result<Vec<LocalLocation>, Error> {
        if album.source() != LOCAL_SOURCE_KEY {
            return Ok(Vec::new());
        }
        let connection = self.reader();
        let mut statement = connection.prepare(
            "SELECT l.volume_id, l.root_path, l.relative_path, l.size, l.mtime,
                    l.available, COALESCE(t.primary_location = l.id, 0), l.title,
                    l.artist, l.album_id, l.album_artist, l.track_number,
                    l.track_total, l.disc_number, l.disc_total, l.year, l.genre,
                    l.replay_gain_track_db, l.replay_gain_track_peak,
                    l.replay_gain_album_db, l.replay_gain_album_peak, l.explicit,
                    l.has_lyrics, l.art_id, l.track_id, l.album_title,
                    l.compilation, l.art_origin
             FROM locations l LEFT JOIN tracks t ON t.id = l.track_id
             WHERE l.album_id = :album
             ORDER BY l.disc_number IS NULL, l.disc_number,
                      l.track_number IS NULL, l.track_number, l.id",
        )?;
        let locations = statement
            .query_map(named_params! { ":album": album.id() }, location_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(locations)
    }

    /// The artists of the track's primary location, in tag order (V2-D6: tags
    /// belong to locations; V2-D29's `track_artists` is now
    /// `location_artists`). Use [`Index::location_artists`] for album artists
    /// and for a location that is not primary.
    pub fn track_artists(&self, track: &TrackRef) -> Result<Vec<ArtistRef>, Error> {
        if track.source() != LOCAL_SOURCE_KEY {
            return Ok(Vec::new());
        }
        let connection = self.reader();
        let mut statement = connection.prepare_cached(
            "SELECT la.artist_id FROM location_artists la
             JOIN locations l ON l.id = la.location_id
             JOIN tracks t ON t.primary_location = l.id
             WHERE t.id = :id AND la.role = 'artist'
             ORDER BY la.position",
        )?;
        let ids = statement
            .query_map(named_params! { ":id": track.id() }, |row| {
                row.get::<_, String>(0)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut artists = Vec::with_capacity(ids.len());
        for id in ids {
            artists.push(ArtistRef::new(LOCAL_SOURCE_KEY, &id)?);
        }
        Ok(artists)
    }

    /// The artists `location` credits in `role`, in tag order. This is the
    /// per-location credit list (V2-D6); an artist page lists album artists by
    /// default and track artists on a toggle (V2-D41).
    pub fn location_artists(
        &self,
        location: &LocationKey,
        role: ArtistRole,
    ) -> Result<Vec<ArtistRef>, Error> {
        let connection = self.reader();
        let mut statement = connection.prepare_cached(
            "SELECT la.artist_id FROM location_artists la
             JOIN locations l ON l.id = la.location_id
             WHERE l.volume_id = :volume_id AND l.root_path = :root_path
               AND l.relative_path = :relative_path AND la.role = :role
             ORDER BY la.position",
        )?;
        let ids = statement
            .query_map(
                named_params! {
                    ":volume_id": location.root.volume.as_str(),
                    ":root_path": location.root.path_in_volume,
                    ":relative_path": location.relative_path,
                    ":role": role.as_str(),
                },
                |row| row.get::<_, String>(0),
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut artists = Vec::with_capacity(ids.len());
        for id in ids {
            artists.push(ArtistRef::new(LOCAL_SOURCE_KEY, &id)?);
        }
        Ok(artists)
    }

    /// The location if it is indexed with this size and modification time;
    /// `None` when it is new or changed and the scanner must read it again
    /// (V2-D8).
    pub fn unchanged(
        &self,
        location: &LocationKey,
        size: u64,
        mtime: i64,
    ) -> Result<Option<ExistingFile>, Error> {
        let connection = self.reader();
        let row = connection
            .query_row(
                "SELECT track_id, available, added_at IS NOT NULL, album_id, art_origin
                 FROM locations
                 WHERE volume_id = :volume_id AND root_path = :root_path
                   AND relative_path = :relative_path AND size = :size AND mtime = :mtime",
                named_params! {
                    ":volume_id": location.root.volume.as_str(),
                    ":root_path": location.root.path_in_volume,
                    ":relative_path": location.relative_path,
                    ":size": i64::try_from(size).unwrap_or(i64::MAX),
                    ":mtime": mtime,
                },
                |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, bool>(1)?,
                        row.get::<_, bool>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, Option<String>>(4)?,
                    ))
                },
            )
            .optional()?;
        row.map(|(track_id, available, has_added_time, album, art_origin)| {
            Ok(ExistingFile {
                track: track_id
                    .map(|id| TrackRef::new(LOCAL_SOURCE_KEY, &id))
                    .transpose()?,
                available,
                has_added_time,
                album,
                art_origin: art_origin.as_deref().and_then(ArtOrigin::from_stored),
            })
        })
        .transpose()
    }

    /// The rules `root` was last fully scanned under. `None` for a root no complete
    /// scan has recorded, whose files then get both rules applied again.
    pub fn root_scan_rules(&self, root: &LibraryRoot) -> Result<Option<ScanRules>, Error> {
        let connection = self.reader();
        Ok(connection
            .query_row(
                "SELECT prefer_folder, tag_reader FROM root_scan
                 WHERE volume_id = :volume_id AND root_path = :root_path",
                named_params! {
                    ":volume_id": root.volume.as_str(),
                    ":root_path": root.path_in_volume,
                },
                |row| {
                    Ok(ScanRules {
                        prefer_folder_art: row.get(0)?,
                        tag_reader: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// The albums of the files directly in `folder` of `root` (root-relative, `""` for
    /// the root itself), other than `except`: the distinct album ids, files with no album
    /// title left out. The tag write path asks it whether a folder holds one album, which
    /// a folder image needs to stand for that album (V2-D30).
    pub fn folder_albums(
        &self,
        root: &LibraryRoot,
        folder: &str,
        except: &str,
    ) -> Result<Vec<String>, Error> {
        let prefix = if folder.is_empty() {
            String::new()
        } else {
            format!("{folder}/")
        };
        let connection = self.reader();
        // `substr` and `instr`, not LIKE: a folder name may hold `%` or `_`.
        let mut statement = connection.prepare_cached(
            "SELECT DISTINCT album_id FROM locations
             WHERE volume_id = :volume_id AND root_path = :root_path
               AND album_id IS NOT NULL AND relative_path <> :except
               AND substr(relative_path, 1, length(:prefix)) = :prefix
               AND instr(substr(relative_path, length(:prefix) + 1), '/') = 0
             ORDER BY album_id",
        )?;
        let rows = statement.query_map(
            named_params! {
                ":volume_id": root.volume.as_str(),
                ":root_path": root.path_in_volume,
                ":except": except,
                ":prefix": prefix,
            },
            |row| row.get::<_, String>(0),
        )?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Every location of `root`, ordered by relative path. The scanner reads
    /// this once per root: a path it did not see during the walk is gone
    /// (unless the root itself could not be read) and is removed (V2-D8).
    pub fn root_locations(&self, root: &LibraryRoot) -> Result<Vec<IndexedPath>, Error> {
        let connection = self.reader();
        let mut statement = connection.prepare_cached(
            "SELECT relative_path, available FROM locations
             WHERE volume_id = :volume_id AND root_path = :root_path
             ORDER BY relative_path",
        )?;
        let rows = statement.query_map(
            named_params! {
                ":volume_id": root.volume.as_str(),
                ":root_path": root.path_in_volume,
            },
            |row| {
                Ok(IndexedPath {
                    relative_path: row.get(0)?,
                    available: row.get(1)?,
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// The track each location carries, in the order given (V2-D22): `None` for a
    /// location the index does not hold, and for one still indexing (no audio key
    /// yet). A location whose file is unavailable still names its track. One read
    /// for the whole list.
    pub fn location_tracks(
        &self,
        locations: &[LocationKey],
    ) -> Result<Vec<Option<TrackRef>>, Error> {
        let connection = self.reader();
        let mut statement = connection.prepare_cached(
            "SELECT track_id FROM locations
             WHERE volume_id = :volume_id AND root_path = :root_path
               AND relative_path = :relative_path",
        )?;
        let mut found = Vec::with_capacity(locations.len());
        for location in locations {
            let id = statement
                .query_row(
                    named_params! {
                        ":volume_id": location.root.volume.as_str(),
                        ":root_path": location.root.path_in_volume,
                        ":relative_path": location.relative_path,
                    },
                    |row| row.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten();
            found.push(
                id.map(|id| TrackRef::new(LOCAL_SOURCE_KEY, &id))
                    .transpose()?,
            );
        }
        Ok(found)
    }

    /// Up to `limit` available locations whose files carry the image `art`
    /// (V2-D30), primary copies first and then in path order. The image's
    /// bytes are the file's embedded picture or its folder image. The index
    /// does not check them: an edited file keeps its row until the next scan,
    /// so the caller reads the bytes and compares their hash with `art`.
    pub fn art_sources(&self, art: &ArtRef, limit: u32) -> Result<Vec<LocalLocation>, Error> {
        if art.source() != LOCAL_SOURCE_KEY {
            return Ok(Vec::new());
        }
        let connection = self.reader();
        let mut statement = connection.prepare_cached(ART_SOURCES)?;
        let locations = statement
            .query_map(
                named_params! {
                    ":art": art.id(),
                    ":limit": i64::from(limit),
                },
                location_from_row,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(locations)
    }

    /// Row counts per table, for the write path's tests and the rebuild check.
    pub fn counts(&self) -> Result<Counts, Error> {
        let connection = self.reader();
        let count = |sql: &str| -> rusqlite::Result<u64> {
            let value: i64 = connection.query_row(sql, [], |row| row.get(0))?;
            Ok(u64::try_from(value).unwrap_or(0))
        };
        Ok(Counts {
            tracks: count("SELECT count(*) FROM tracks")?,
            locations: count("SELECT count(*) FROM locations")?,
            indexing: count("SELECT count(*) FROM locations WHERE track_id IS NULL")?,
            albums: count("SELECT count(*) FROM albums")?,
            artists: count("SELECT count(*) FROM artists")?,
            location_artists: count("SELECT count(*) FROM location_artists")?,
            art: count("SELECT count(*) FROM art")?,
            analysis: count("SELECT count(*) FROM analysis")?,
            search: count("SELECT count(*) FROM locations_fts")?,
        })
    }
}

/// The copies of one image, primary copies first (see [`Index::art_sources`]). The
/// filter on `art_id` is served by `locations_art` (schema version 2), which the
/// migration test checks with `EXPLAIN QUERY PLAN`.
const ART_SOURCES: &str = "SELECT l.volume_id, l.root_path, l.relative_path, l.size, l.mtime,
        l.available, COALESCE(t.primary_location = l.id, 0), l.title,
        l.artist, l.album_id, l.album_artist, l.track_number,
        l.track_total, l.disc_number, l.disc_total, l.year, l.genre,
        l.replay_gain_track_db, l.replay_gain_track_peak,
        l.replay_gain_album_db, l.replay_gain_album_peak, l.explicit,
        l.has_lyrics, l.art_id, l.track_id, l.album_title,
        l.compilation, l.art_origin
 FROM locations l LEFT JOIN tracks t ON t.id = l.track_id
 WHERE l.art_id = :art AND l.available = 1
   AND l.art_origin IN ('embedded', 'folder')
 ORDER BY COALESCE(t.primary_location = l.id, 0) DESC,
          l.volume_id, l.root_path, l.relative_path
 LIMIT :limit";

fn location_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<LocalLocation> {
    Ok(LocalLocation {
        root: LibraryRoot {
            volume: VolumeId::from_stored(row.get::<_, String>(0)?),
            path_in_volume: row.get(1)?,
            label: None,
        },
        relative_path: row.get(2)?,
        track: optional_ref(24, row.get(24)?)?,
        size: u64::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
        mtime: row.get(4)?,
        available: row.get(5)?,
        primary: row.get(6)?,
        title: row.get(7)?,
        artist: row.get(8)?,
        album: optional_ref(9, row.get(9)?)?,
        album_artist: row.get(10)?,
        track_number: row.get(11)?,
        track_total: row.get(12)?,
        disc_number: row.get(13)?,
        disc_total: row.get(14)?,
        year: row.get(15)?,
        genres: split_genres(row.get(16)?),
        replay_gain: ReplayGain {
            track_gain_db: row.get(17)?,
            track_peak: row.get(18)?,
            album_gain_db: row.get(19)?,
            album_peak: row.get(20)?,
        },
        explicit: row.get(21)?,
        has_lyrics: row.get(22)?,
        art: optional_ref(23, row.get(23)?)?,
        album_title: row.get(25)?,
        compilation: row.get(26)?,
        art_origin: row
            .get::<_, Option<String>>(27)?
            .as_deref()
            .and_then(ArtOrigin::from_stored),
    })
}

/// Rebuilds a local ref from a stored id. A hand-damaged row reports a
/// conversion error instead of panicking.
fn optional_ref<K: RefKind>(column: usize, id: Option<String>) -> rusqlite::Result<Option<Ref<K>>> {
    let Some(id) = id else {
        return Ok(None);
    };
    Ref::new(LOCAL_SOURCE_KEY, &id).map(Some).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(error))
    })
}

fn split_genres(text: Option<String>) -> Vec<String> {
    text.map(|text| {
        text.split(';')
            .map(str::trim)
            .filter(|genre| !genre.is_empty())
            .map(str::to_owned)
            .collect()
    })
    .unwrap_or_default()
}

fn duration_from_millis(millis: Option<i64>) -> Duration {
    Duration::from_millis(u64::try_from(millis.unwrap_or(0)).unwrap_or(0))
}

// ---------------------------------------------------------------------------
// Browsing and search (V2-D11, V2-D41).
//
// Every statement here is either a constant or assembled from constants and
// the two fixed keywords `ASC` / `DESC`; user text only ever reaches the SQL
// as a bound parameter. Pages are `LIMIT` / `OFFSET` over an order that ends
// in a unique key, so paging is stable.
//
// A track's summary comes from its primary location's tags (V2-D6). A list of
// albums, artists or a track filtered by album or artist lists locations
// instead, so the same audio shows with each copy's own tags.
// ---------------------------------------------------------------------------

/// What a folder holds, its subfolders included (the Folders page, UP plan T5).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderStats {
    /// Keyed files.
    pub tracks: u32,
    pub duration_secs: u32,
    /// The image on most of its files.
    pub art: Option<ArtRef>,
    /// Its four most used images, most used first, for a collage; empty when it
    /// has fewer than four.
    pub covers: Vec<ArtRef>,
    /// The album, when every file in it is on that one album.
    pub album: Option<AlbumRef>,
}

/// One row of a folder listing.
// A folder page is a one-off result of at most a page of rows, and a track row
// already owns its strings: boxing it would add an allocation per row without
// shrinking the page (the same reasoning as core's `FolderEntry`).
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum FolderItem {
    /// A subfolder: its name, its path below the root, and what it holds.
    Folder {
        name: String,
        path: String,
        stats: FolderStats,
    },
    /// A file that carries a track. A file still indexing has no ref and is
    /// not listed.
    Track(TrackSummary),
}

/// The year of an album: the year of its lowest keyed location (the same
/// rule as the album's title, V2-D29).
const ALBUM_YEAR: &str = "(SELECT l.year FROM locations l
    WHERE l.album_id = a.id AND l.track_id IS NOT NULL
    ORDER BY l.volume_id, l.root_path, l.relative_path LIMIT 1)";

/// The year of the album location `l` is on, as `ALBUM_YEAR` reads it, so an album
/// whose files disagree on the year stays together; the file's own year off an album.
const TRACK_ALBUM_YEAR: &str = "COALESCE((SELECT y.year FROM locations y
    WHERE y.album_id = l.album_id AND y.track_id IS NOT NULL
    ORDER BY y.volume_id, y.root_path, y.relative_path LIMIT 1), l.year)";

/// The artist id of album `a` when it has no album artist and every credited artist
/// on its keyed locations is the same one (UP-D5); NULL otherwise. An album keyed by
/// its folder (no album artist, V2-D29) whose files all name one artist reads as
/// that artist's album: shown under their name, sorted by it, and listed on the
/// Artists page as one of their albums. Nothing is written; the album's key and id
/// stay as they are.
const SOLE_ARTIST: &str = "(SELECT CASE WHEN COUNT(DISTINCT s.artist_id) = 1
            THEN MIN(s.artist_id) END
        FROM locations sl
        JOIN location_artists s ON s.location_id = sl.id AND s.role = 'artist'
        WHERE sl.album_id = a.id AND sl.track_id IS NOT NULL)";

/// Whether album `a` has no album artist of its own (the condition of [`SOLE_ARTIST`]).
const NO_ALBUM_ARTIST: &str = "NULLIF(a.album_artist, '') IS NULL";

/// An album is listed when it has at least one keyed location; with a genre, when one of
/// them has it.
fn album_filter() -> String {
    format!(
        "EXISTS (SELECT 1 FROM locations k
            WHERE k.album_id = a.id AND k.track_id IS NOT NULL)
        AND (:genres IS NULL OR EXISTS (SELECT 1 FROM locations g
            WHERE g.album_id = a.id AND g.track_id IS NOT NULL AND {}))",
        has_genre("g.genre")
    )
}

/// What a list asks of the genre: any, one of these stored texts (bound to `:genres`), or
/// something no file has.
enum GenreScope {
    Any,
    Texts(String),
    Unknown,
}

/// The genres asked for as the filters bind them; blank ones ask for nothing.
fn genre_scope(connection: &Connection, genres: &[String]) -> rusqlite::Result<GenreScope> {
    if genres.iter().all(|genre| genre.trim().is_empty()) {
        return Ok(GenreScope::Any);
    }
    Ok(match Genres::read(connection)?.texts_of(genres) {
        Some(texts) => GenreScope::Texts(texts),
        None => GenreScope::Unknown,
    })
}

/// Who the keyed locations with each genre text are credited to, in any role.
const GENRE_ARTISTS: &str = "SELECT DISTINCT l.genre, la.artist_id
    FROM location_artists la JOIN locations l ON l.id = la.location_id
    WHERE l.track_id IS NOT NULL AND l.genre IS NOT NULL";

/// An artist is listed when a keyed location credits them: as its album artist, as the sole
/// artist of an album that has none (UP-D5), or in any role with `:all`; with a genre, when
/// one of those locations has it.
fn artist_filter() -> String {
    format!(
        "EXISTS (SELECT 1 FROM location_artists la
            JOIN locations l ON l.id = la.location_id
            WHERE la.artist_id = ar.id AND l.track_id IS NOT NULL AND {}
              AND (:all = 1 OR la.role = 'album_artist'
                   OR (la.role = 'artist' AND EXISTS (SELECT 1 FROM albums a
                       WHERE a.id = l.album_id AND {NO_ALBUM_ARTIST}
                         AND {SOLE_ARTIST} = ar.id))))",
        has_genre("l.genre")
    )
}

/// Track rows: one per track, from its primary location. Used when no album or
/// artist scopes the list.
const TRACK_FROM: &str = "FROM tracks t JOIN locations l ON l.id = t.primary_location
    WHERE :album IS NULL AND :artist IS NULL
      AND (:filter IS NULL OR t.id IN (SELECT k.track_id FROM locations_fts
          JOIN locations k ON k.id = locations_fts.rowid
          WHERE locations_fts MATCH :filter))";

/// Location rows: one per copy, with that copy's tags. Used for an album's or
/// an artist's tracks (V2-D6).
const LOCATION_FROM: &str = "FROM locations l JOIN tracks t ON t.id = l.track_id
    WHERE l.track_id IS NOT NULL
      AND (:album IS NULL OR l.album_id = :album)
      AND (:artist IS NULL OR EXISTS (SELECT 1 FROM location_artists la
          WHERE la.location_id = l.id AND la.artist_id = :artist))
      AND (:filter IS NULL OR l.id IN (SELECT locations_fts.rowid FROM locations_fts
          WHERE locations_fts MATCH :filter))";

/// The cover looked up for album `a` (V2-D44): a downloaded image, a `local` ref like
/// the files' own. Used only where no file of the album has an image.
const FETCHED_COVER: &str = "(SELECT f.art_id FROM fetched_art f
    WHERE f.kind = 'album' AND f.subject = a.id AND f.art_source = 'local'
    ORDER BY f.checked_at DESC, f.service LIMIT 1)";

/// The columns of a track summary, from one location `l` joined to its track `t`. They
/// are read by position in [`summary_row`]. A file with no image shows the cover looked
/// up for its album, if there is one.
macro_rules! summary_columns {
    () => {
        "t.id, l.title, l.artist, l.album_id, l.album_title,
        l.track_number, l.disc_number, l.year, l.explicit,
        COALESCE(l.art_id, (SELECT f.art_id FROM fetched_art f
            WHERE f.kind = 'album' AND f.subject = l.album_id AND f.art_source = 'local'
            ORDER BY f.checked_at DESC, f.service LIMIT 1)),
        t.codec, t.sample_rate, t.bit_depth, t.channels, t.bitrate_kbps, t.duration_ms,
        l.id, l.relative_path,
        EXISTS (SELECT 1 FROM locations x WHERE x.track_id = t.id AND x.available = 1)"
    };
}

/// One track summary.
const SUMMARY_SQL: &str = concat!(
    "SELECT ",
    summary_columns!(),
    " FROM locations l JOIN tracks t ON t.id = l.track_id
    WHERE l.id = :location"
);

/// The summaries of a list of locations, a JSON array of ids, each with its place in the
/// list (column 19). A query for each of them cost a 20,000-track list over a second.
const SUMMARIES_SQL: &str = concat!(
    "SELECT ",
    summary_columns!(),
    ", page.key
    FROM json_each(:locations) page
    CROSS JOIN locations l ON l.id = page.value
    JOIN tracks t ON t.id = l.track_id"
);

/// The artist credits of the same list, in tag order (role `artist`).
const SUMMARIES_ARTISTS_SQL: &str = "SELECT page.key, la.artist_id, la.name
    FROM json_each(:locations) page
    CROSS JOIN location_artists la ON la.location_id = page.value AND la.role = 'artist'
    ORDER BY page.key, la.position";

// The FTS table is named in full, never aliased. `bm25()` is not allowed inside
// an aggregate, and SQLite flattens a subquery into an aggregate's outer query,
// so these return one row per hit, best first, and the caller keeps the first
// `limit` distinct keys (see `distinct_best`).
const SEARCH_TRACK_HITS: &str = "SELECT l.track_id, bm25(locations_fts) AS score
    FROM locations_fts JOIN locations l ON l.id = locations_fts.rowid
    WHERE locations_fts MATCH :query AND l.track_id IS NOT NULL
    ORDER BY score, l.track_id";

const SEARCH_ALBUM_HITS: &str = "SELECT l.album_id, bm25(locations_fts) AS score
    FROM locations_fts JOIN locations l ON l.id = locations_fts.rowid
    WHERE locations_fts MATCH :query AND l.album_id IS NOT NULL AND l.track_id IS NOT NULL
    ORDER BY score, l.album_id";

/// Artists are the track credits of the hits: an album artist is the album's,
/// so a compilation's "Various Artists" is not an artist a track matched.
const SEARCH_ARTIST_HITS: &str = "SELECT la.artist_id, bm25(locations_fts) AS score
    FROM locations_fts
    JOIN locations l ON l.id = locations_fts.rowid
    JOIN location_artists la ON la.location_id = l.id AND la.role = 'artist'
    WHERE locations_fts MATCH :query AND l.track_id IS NOT NULL
    ORDER BY score, la.artist_id";

/// The names a search finds a track by, as `locations_fts` holds them, each with how many
/// copies have it: what a search that finds nothing is compared with.
const SEARCH_NAMES: &str = "SELECT title, COUNT(*) FROM locations
        WHERE track_id IS NOT NULL AND title IS NOT NULL GROUP BY title
    UNION ALL SELECT artist, COUNT(*) FROM locations
        WHERE track_id IS NOT NULL AND artist IS NOT NULL GROUP BY artist
    UNION ALL SELECT album_title, COUNT(*) FROM locations
        WHERE track_id IS NOT NULL AND album_title IS NOT NULL GROUP BY album_title";

/// What a source answers when it finds nothing.
fn no_hits() -> SearchHits {
    SearchHits {
        tracks: Vec::new(),
        albums: Vec::new(),
        artists: Vec::new(),
        genres: Vec::new(),
        corrected: None,
    }
}

/// The best `cap` hits for exactly `text`.
fn hits_for(connection: &Connection, text: &str, cap: usize) -> Result<SearchHits, Error> {
    let Some(query) = fts_expression(text) else {
        return Ok(no_hits());
    };
    let params: [(&str, &dyn ToSql); 1] = [(":query", &query)];

    let track_ids = distinct_best(connection, SEARCH_TRACK_HITS, &params, cap)?;
    let mut tracks = Vec::with_capacity(track_ids.len());
    for id in track_ids {
        if let Some(track) = primary_summary(connection, &TrackRef::new(LOCAL_SOURCE_KEY, &id)?)? {
            tracks.push(track);
        }
    }

    let album_ids = distinct_best(connection, SEARCH_ALBUM_HITS, &params, cap)?;
    let mut albums = Vec::with_capacity(album_ids.len());
    for id in album_ids {
        if let Some(album) = album_summary(connection, &id)? {
            albums.push(album);
        }
    }

    let artist_ids = distinct_best(connection, SEARCH_ARTIST_HITS, &params, cap)?;
    let mut artists = Vec::with_capacity(artist_ids.len());
    for id in artist_ids {
        if let Some(artist) = artist_summary(connection, &id)? {
            artists.push(artist);
        }
    }

    Ok(SearchHits {
        tracks,
        albums,
        artists,
        genres: Genres::read(connection)?.matching(text, cap),
        corrected: None,
    })
}

/// The first `limit` distinct keys of a column, in the order the query gives
/// its rows (best rank first).
fn distinct_best(
    connection: &Connection,
    sql: &str,
    params: &[(&str, &dyn ToSql)],
    limit: usize,
) -> rusqlite::Result<Vec<String>> {
    let mut statement = connection.prepare(sql)?;
    let mut rows = statement.query(params)?;
    let mut seen = BTreeSet::new();
    let mut keys = Vec::new();
    while keys.len() < limit {
        let Some(row) = rows.next()? else {
            break;
        };
        let key: String = row.get(0)?;
        if seen.insert(key.clone()) {
            keys.push(key);
        }
    }
    Ok(keys)
}

/// The order of an album grid. The key fragments are fixed; only the direction
/// keyword varies.
fn album_order(sort: AlbumSort, direction: SortDirection) -> String {
    let d = direction_sql(direction);
    // The name an album shows under (`album_summary`): its album artist, else its
    // sole track artist (UP-D5). COALESCE stops at the first value, so the subquery
    // runs only for albums with no album artist.
    let artist = format!(
        "COALESCE(NULLIF(a.album_artist, ''),
            (SELECT ar.name FROM artists ar WHERE ar.id = {SOLE_ARTIST}), '')"
    );
    let key = match sort {
        AlbumSort::Artist => {
            format!("{artist} COLLATE NOCASE {d}, a.title COLLATE NOCASE {d}")
        }
        AlbumSort::Title => {
            format!("a.title COLLATE NOCASE {d}, {artist} COLLATE NOCASE {d}")
        }
        AlbumSort::Year => format!("{ALBUM_YEAR} {d}, a.title COLLATE NOCASE {d}"),
        AlbumSort::RecentlyAdded => format!("a.rowid {d}"),
    };
    format!("{key}, a.id ASC")
}

/// When an artist's first track arrived, in Unix seconds, for the artist list's
/// newest-first order: the earliest added time of any track credited to it. A track
/// keeps its time across moves (`track_added`); a file without one gives its own
/// `added_at`, and a row from before that column its modification time.
const ARTIST_ADDED: &str = "(SELECT MIN(COALESCE(ta.added_at, l.added_at, l.mtime / 1000000000))
    FROM location_artists la
    JOIN locations l ON l.id = la.location_id
    LEFT JOIN track_added ta ON ta.track_id = l.track_id
    WHERE la.artist_id = ar.id AND l.track_id IS NOT NULL)";

/// The order of a track table. Recently added is the track's own row order:
/// a track row is created when its first copy is indexed.
fn track_order(sort: TrackSort, direction: SortDirection) -> String {
    let d = direction_sql(direction);
    let album = format!(
        "COALESCE(l.album_title, '') COLLATE NOCASE {d}, l.disc_number {d}, \
         l.track_number {d}, COALESCE(l.title, '') COLLATE NOCASE {d}"
    );
    let key = match sort {
        TrackSort::Title => format!("COALESCE(l.title, '') COLLATE NOCASE {d}"),
        TrackSort::Artist => format!(
            "COALESCE(l.artist, '') COLLATE NOCASE {d}, COALESCE(l.title, '') COLLATE NOCASE {d}"
        ),
        TrackSort::Album => album,
        TrackSort::Year => {
            format!("{TRACK_ALBUM_YEAR} IS NULL, {TRACK_ALBUM_YEAR} {d}, {album}")
        }
        TrackSort::RecentlyAdded => format!("t.rowid {d}"),
    };
    format!("{key}, t.id ASC, l.id ASC")
}

fn direction_sql(direction: SortDirection) -> &'static str {
    match direction {
        SortDirection::Ascending => "ASC",
        SortDirection::Descending => "DESC",
    }
}

/// A user's text as an FTS5 query (V2-D11): every whitespace-separated term is
/// a quoted phrase, so quotes, `*`, `NEAR`, `-`, `:` and the boolean words
/// never reach the query grammar. The last term is a prefix, so a half-typed
/// word still finds its tracks. Terms with no letter or digit cannot match a
/// token and are dropped; `None` when nothing is left.
pub(crate) fn fts_expression(text: &str) -> Option<String> {
    let terms: Vec<String> = text
        .split_whitespace()
        .map(|term| term.chars().filter(|c| !c.is_control()).collect::<String>())
        .filter(|term| term.chars().any(char::is_alphanumeric))
        .collect();
    let last = terms.len().checked_sub(1)?;
    let mut expression = String::new();
    for (index, term) in terms.iter().enumerate() {
        if index > 0 {
            expression.push(' ');
        }
        expression.push('"');
        expression.push_str(&term.replace('"', "\"\""));
        expression.push('"');
        if index == last {
            expression.push('*');
        }
    }
    Some(expression)
}

/// The file name without its extension, the title of a file with no title tag.
fn file_stem(relative_path: &str) -> String {
    Path::new(relative_path).file_stem().map_or_else(
        || relative_path.to_owned(),
        |stem| stem.to_string_lossy().into_owned(),
    )
}

/// A stored id as a ref of kind `K`, reporting a damaged row as a conversion
/// failure instead of panicking.
fn ref_column<K: RefKind>(column: usize, id: &str) -> rusqlite::Result<Ref<K>> {
    Ref::new(LOCAL_SOURCE_KEY, id).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(error))
    })
}

fn summary_row(row: &Row<'_>, artists: Vec<ArtistLink>) -> rusqlite::Result<TrackSummary> {
    let track: TrackRef = ref_column(0, &row.get::<_, String>(0)?)?;
    let relative_path: String = row.get(17)?;
    let title = row
        .get::<_, Option<String>>(1)?
        .unwrap_or_else(|| file_stem(&relative_path));
    let duration_ms: i64 = row.get::<_, Option<i64>>(15)?.unwrap_or(0);
    Ok(TrackSummary {
        track,
        title,
        artist: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
        artists,
        album: row.get(4)?,
        album_ref: optional_ref(3, row.get(3)?)?,
        duration_secs: u32::try_from(duration_ms.max(0) / 1000).unwrap_or(u32::MAX),
        art: optional_ref(9, row.get(9)?)?,
        track_number: row.get(5)?,
        disc_number: row.get(6)?,
        year: row.get(7)?,
        explicit: row.get(8)?,
        format: Some(AudioFormat {
            codec: row.get(10)?,
            sample_rate: row.get(11)?,
            bit_depth: row.get(12)?,
            channels: row.get(13)?,
            bitrate_kbps: row.get(14)?,
        }),
        quality: None,
        available: row.get(18)?,
    })
}

/// The summary of one location's track, `None` for a location still indexing.
fn summary_at(connection: &Connection, location: i64) -> rusqlite::Result<Option<TrackSummary>> {
    let mut statement = connection.prepare_cached(SUMMARY_SQL)?;
    let mut rows = statement.query(named_params! { ":location": location })?;
    match rows.next()? {
        Some(row) => summary_row(row, artist_links(connection, location)?).map(Some),
        None => Ok(None),
    }
}

/// [`summary_at`] for each of `locations`, in order, without those still indexing: two
/// statements for the whole list.
fn summaries_at(connection: &Connection, locations: &[i64]) -> rusqlite::Result<Vec<TrackSummary>> {
    if locations.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<String> = locations.iter().map(i64::to_string).collect();
    let ids = format!("[{}]", ids.join(","));
    let place = |row: &Row<'_>, column: usize| -> rusqlite::Result<usize> {
        let key: i64 = row.get(column)?;
        usize::try_from(key).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(column, key))
    };

    let mut credits: Vec<Vec<ArtistLink>> = vec![Vec::new(); locations.len()];
    let mut statement = connection.prepare_cached(SUMMARIES_ARTISTS_SQL)?;
    let mut rows = statement.query(named_params! { ":locations": ids })?;
    while let Some(row) = rows.next()? {
        let artist = ref_column(1, &row.get::<_, String>(1)?)?;
        credits[place(row, 0)?].push(ArtistLink {
            artist,
            name: row.get(2)?,
        });
    }

    let mut found: Vec<Option<TrackSummary>> = vec![None; locations.len()];
    let mut statement = connection.prepare_cached(SUMMARIES_SQL)?;
    let mut rows = statement.query(named_params! { ":locations": ids })?;
    while let Some(row) = rows.next()? {
        let at = place(row, 19)?;
        found[at] = Some(summary_row(row, std::mem::take(&mut credits[at]))?);
    }
    Ok(found.into_iter().flatten().collect())
}

/// A track's summary from its primary copy (V2-D6). `None` for a ref from
/// another source or a track the index does not know.
fn primary_summary(
    connection: &Connection,
    track: &TrackRef,
) -> rusqlite::Result<Option<TrackSummary>> {
    if track.source() != LOCAL_SOURCE_KEY {
        return Ok(None);
    }
    let primary: Option<Option<i64>> = connection
        .query_row(
            "SELECT primary_location FROM tracks WHERE id = :track",
            named_params! { ":track": track.id() },
            |row| row.get(0),
        )
        .optional()?;
    match primary.flatten() {
        Some(location) => summary_at(connection, location),
        None => Ok(None),
    }
}

/// The artist credits of one location, in tag order (role `artist`).
fn artist_links(connection: &Connection, location: i64) -> rusqlite::Result<Vec<ArtistLink>> {
    let mut statement = connection.prepare_cached(
        "SELECT artist_id, name FROM location_artists
         WHERE location_id = :location AND role = 'artist'
         ORDER BY position",
    )?;
    let credits = statement
        .query_map(named_params! { ":location": location }, |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    credits
        .into_iter()
        .map(|(id, name)| {
            Ok(ArtistLink {
                artist: ref_column(0, &id)?,
                name,
            })
        })
        .collect()
}

/// The album artist credits of an album's lowest keyed location (the rule the
/// album's own display artist follows).
fn album_artist_links(connection: &Connection, album: &str) -> rusqlite::Result<Vec<ArtistLink>> {
    let mut statement = connection.prepare_cached(
        "SELECT la.artist_id, la.name FROM location_artists la
         WHERE la.location_id = (
             SELECT l.id FROM locations l
             WHERE l.album_id = :album AND l.track_id IS NOT NULL
             ORDER BY l.volume_id, l.root_path, l.relative_path LIMIT 1)
           AND la.role = 'album_artist'
         ORDER BY la.position",
    )?;
    let credits = statement
        .query_map(named_params! { ":album": album }, |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    credits
        .into_iter()
        .map(|(id, name)| {
            Ok(ArtistLink {
                artist: ref_column(0, &id)?,
                name,
            })
        })
        .collect()
}

/// One album's summary, `None` when no keyed copy is on the album: an album
/// known only from files still indexing is not found, as in the album grid.
fn album_summary(connection: &Connection, album: &str) -> rusqlite::Result<Option<AlbumSummary>> {
    let sql = format!(
        "SELECT a.title, NULLIF(a.album_artist, ''), a.compilation,
            (SELECT COUNT(*) FROM locations l
             WHERE l.album_id = a.id AND l.track_id IS NOT NULL),
            {ALBUM_YEAR},
            COALESCE(
                (SELECT l.art_id FROM locations l
                 WHERE l.album_id = a.id AND l.track_id IS NOT NULL AND l.art_id IS NOT NULL
                 GROUP BY l.art_id ORDER BY COUNT(*) DESC, l.art_id LIMIT 1),
                {FETCHED_COVER}),
            CASE WHEN {NO_ALBUM_ARTIST} THEN
                (SELECT ar.id || char(31) || ar.name FROM artists ar WHERE ar.id = {SOLE_ARTIST})
            END
         FROM albums a WHERE a.id = :album
           AND EXISTS (SELECT 1 FROM locations k
                       WHERE k.album_id = a.id AND k.track_id IS NOT NULL)"
    );
    let mut statement = connection.prepare_cached(&sql)?;
    let mut rows = statement.query(named_params! { ":album": album })?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let title: String = row.get(0)?;
    let album_artist: Option<String> = row.get(1)?;
    let compilation: bool = row.get(2)?;
    let track_count: u32 = row.get(3)?;
    let year: Option<u32> = row.get(4)?;
    let art: Option<String> = row.get(5)?;
    let sole: Option<String> = row.get(6)?;
    let album_ref: AlbumRef = ref_column(0, album)?;
    drop(rows);
    // No album artist, one track artist: the album is theirs (UP-D5). The id and name
    // come back joined by a unit separator, which neither an id nor a tag name holds.
    let sole = sole.and_then(|joined| {
        joined
            .split_once('\u{1f}')
            .map(|(id, name)| (id.to_owned(), name.to_owned()))
    });
    let (artist, artists) = match (album_artist, sole) {
        (Some(name), _) => (name, album_artist_links(connection, album)?),
        (None, Some((id, name))) => (
            name.clone(),
            vec![ArtistLink {
                artist: ref_column(6, &id)?,
                name,
            }],
        ),
        (None, None) => (String::new(), Vec::new()),
    };
    Ok(Some(AlbumSummary {
        album: album_ref,
        title,
        artist,
        artists,
        year,
        art: optional_ref(5, art)?,
        track_count: Some(track_count),
        compilation,
    }))
}

/// An artist's summary when one of their credits is on a keyed copy: an artist
/// known only from a file still indexing is not found, the same as in the
/// artist list.
fn artist_summary(
    connection: &Connection,
    artist: &str,
) -> rusqlite::Result<Option<ArtistSummary>> {
    let mut statement = connection.prepare_cached(
        "SELECT ar.name FROM artists ar
         WHERE ar.id = :artist AND EXISTS (SELECT 1 FROM location_artists la
             JOIN locations l ON l.id = la.location_id
             WHERE la.artist_id = ar.id AND l.track_id IS NOT NULL)",
    )?;
    let mut rows = statement.query(named_params! { ":artist": artist })?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let name: String = row.get(0)?;
    drop(rows);
    artist_with_art(connection, artist, name).map(Some)
}

/// An artist's summary with its picture. A local file holds no artist photo, so the
/// picture is one looked up for them (V2-D44), else a cover of theirs, as TIDAL falls
/// back to an album cover for an artist without one: the image on most of their keyed
/// tracks, an album they are the album artist of first, then the lowest image id.
fn artist_with_art(
    connection: &Connection,
    artist: &str,
    name: String,
) -> rusqlite::Result<ArtistSummary> {
    let mut fetched = connection.prepare_cached(
        "SELECT art_source, art_id FROM fetched_art
         WHERE kind = 'artist' AND subject = :artist AND art_id IS NOT NULL
         ORDER BY checked_at DESC, service LIMIT 1",
    )?;
    let picture: Option<(String, String)> = fetched
        .query_row(named_params! { ":artist": artist }, |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?;
    if let Some((source, id)) = picture {
        let art = ArtRef::new(&source, &id).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(1, Type::Text, Box::new(error))
        })?;
        return Ok(ArtistSummary {
            art: Some(art),
            ..ArtistSummary::new(ref_column(0, artist)?, name)
        });
    }
    let mut statement = connection.prepare_cached(
        "SELECT l.art_id FROM location_artists la
         JOIN locations l ON l.id = la.location_id
         WHERE la.artist_id = :artist AND l.track_id IS NOT NULL AND l.art_id IS NOT NULL
         GROUP BY l.art_id
         ORDER BY MAX(la.role = 'album_artist') DESC, COUNT(*) DESC, l.art_id
         LIMIT 4",
    )?;
    let arts = statement
        .query_map(named_params! { ":artist": artist }, |row| {
            row.get::<_, String>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // Four covers make the grid's collage (UP plan T6); fewer show the first alone.
    let covers = if arts.len() == 4 {
        arts.iter()
            .map(|id| ref_column(0, id))
            .collect::<rusqlite::Result<Vec<ArtRef>>>()?
    } else {
        Vec::new()
    };
    Ok(ArtistSummary {
        art: optional_ref(0, arts.into_iter().next())?,
        covers,
        ..ArtistSummary::new(ref_column(0, artist)?, name)
    })
}

/// What `folder` under `root` holds, its subfolders included (see [`FOLDER_STATS`]).
/// The range is the folder listing's: every path below `folder/` sorts between it
/// and the same text with its final `/` turned into `0`.
fn folder_stats(
    connection: &Connection,
    root: &LibraryRoot,
    folder: &str,
) -> rusqlite::Result<FolderStats> {
    let lower = if folder.is_empty() {
        String::new()
    } else {
        format!("{folder}/")
    };
    let upper = (!folder.is_empty()).then(|| format!("{folder}0"));
    let volume = root.volume.as_str();
    let root_path = root.path_in_volume.as_str();
    let params = named_params! {
        ":volume": volume,
        ":root": root_path,
        ":lower": lower,
        ":upper": upper,
    };
    let mut statement = connection.prepare_cached(FOLDER_STATS)?;
    let (tracks, duration_ms, album) = statement.query_row(params, |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, Option<String>>(2)?,
        ))
    })?;
    let mut statement = connection.prepare_cached(FOLDER_ART)?;
    let arts = statement
        .query_map(params, |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // Four images make the collage, as an artist's do (UP plan T6); fewer show the first alone.
    let covers = if arts.len() == 4 {
        arts.iter()
            .map(|id| ref_column(0, id))
            .collect::<rusqlite::Result<Vec<ArtRef>>>()?
    } else {
        Vec::new()
    };
    Ok(FolderStats {
        tracks: u32::try_from(tracks.max(0)).unwrap_or(u32::MAX),
        duration_secs: u32::try_from(duration_ms.max(0) / 1000).unwrap_or(u32::MAX),
        art: optional_ref(0, arts.into_iter().next())?,
        covers,
        album: optional_ref(2, album)?,
    })
}

/// Runs a query with bound parameters and collects every row.
fn collect_rows<T>(
    connection: &Connection,
    sql: &str,
    params: &[(&str, &dyn ToSql)],
    map: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> rusqlite::Result<Vec<T>> {
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map(params, map)?;
    rows.collect()
}

fn count_rows(
    connection: &Connection,
    sql: &str,
    params: &[(&str, &dyn ToSql)],
) -> rusqlite::Result<u64> {
    let total: i64 = connection.query_row(sql, params, |row| row.get(0))?;
    Ok(u64::try_from(total).unwrap_or(0))
}

fn empty_page<T>() -> Paged<T> {
    Paged {
        items: Vec::new(),
        total: 0,
    }
}

/// `total` as the `u32` the core types carry; a library past `u32::MAX` rows
/// reports the cap rather than wrapping.
fn page_total(total: u64) -> u32 {
    u32::try_from(total).unwrap_or(u32::MAX)
}

impl Index {
    /// One page of the album grid (V2-D41): albums with a keyed location, a
    /// genre filter matching whole genres (as `index::genres` reads them), and the
    /// requested order.
    pub fn album_page(&self, query: &AlbumQuery) -> Result<Paged<AlbumSummary>, Error> {
        let connection = self.reader();
        let genres = match genre_scope(&connection, &query.genres)? {
            GenreScope::Any => None,
            GenreScope::Texts(texts) => Some(texts),
            GenreScope::Unknown => return Ok(empty_page()),
        };
        let filter = album_filter();
        let total = count_rows(
            &connection,
            &format!("SELECT COUNT(*) FROM albums a WHERE {filter}"),
            &[(":genres", &genres)],
        )?;
        let limit = i64::from(query.page.limit);
        let offset = i64::from(query.page.offset);
        let sql = format!(
            "SELECT a.id FROM albums a WHERE {filter}
             ORDER BY {} LIMIT :limit OFFSET :offset",
            album_order(query.sort, query.direction)
        );
        let ids = collect_rows(
            &connection,
            &sql,
            &[
                (":genres", &genres),
                (":limit", &limit),
                (":offset", &offset),
            ],
            |row| row.get::<_, String>(0),
        )?;
        let mut items = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(album) = album_summary(&connection, &id)? {
                items.push(album);
            }
        }
        Ok(Paged {
            items,
            total: page_total(total),
        })
    }

    /// One page of the artist list: album artists by default, every credited
    /// artist with `include_track_artists` (V2-D41). An album's sole track artist
    /// counts as its album artist when it has none (UP-D5). Artists are ordered by
    /// name, or newest first by the day their first track arrived (`ARTIST_ADDED`). With
    /// genres, only those with a track that has them all.
    pub fn artist_page(&self, query: &ArtistQuery) -> Result<Paged<ArtistSummary>, Error> {
        let filter = artist_filter();
        let all = i64::from(query.include_track_artists);
        let limit = i64::from(query.page.limit);
        let offset = i64::from(query.page.offset);
        let connection = self.reader();
        let genres = match genre_scope(&connection, &query.genres)? {
            GenreScope::Any => None,
            GenreScope::Texts(texts) => Some(texts),
            GenreScope::Unknown => return Ok(empty_page()),
        };
        let total = count_rows(
            &connection,
            &format!("SELECT COUNT(*) FROM artists ar WHERE {filter}"),
            &[(":all", &all), (":genres", &genres)],
        )?;
        let order = match query.sort {
            ArtistSort::Name => "ar.name COLLATE NOCASE, ar.id".to_owned(),
            ArtistSort::RecentlyAdded => {
                format!("{ARTIST_ADDED} DESC, ar.name COLLATE NOCASE, ar.id")
            }
        };
        let rows = collect_rows(
            &connection,
            &format!(
                "SELECT ar.id, ar.name FROM artists ar WHERE {filter}
                 ORDER BY {order} LIMIT :limit OFFSET :offset"
            ),
            &[
                (":all", &all),
                (":genres", &genres),
                (":limit", &limit),
                (":offset", &offset),
            ],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )?;
        let items = rows
            .into_iter()
            .map(|(id, name)| artist_with_art(&connection, &id, name))
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Paged {
            items,
            total: page_total(total),
        })
    }

    /// One page of tracks (V2-D41). Without an album or artist the rows are
    /// tracks, from their primary copy; with one, the rows are the copies that
    /// match, each with its own tags.
    pub fn track_page(&self, query: &TrackQuery) -> Result<Paged<TrackSummary>, Error> {
        let album = match &query.album {
            Some(album) if album.source() == LOCAL_SOURCE_KEY => Some(album.id().to_owned()),
            Some(_) => return Ok(empty_page()),
            None => None,
        };
        let artist = match &query.artist {
            Some(artist) if artist.source() == LOCAL_SOURCE_KEY => Some(artist.id().to_owned()),
            Some(_) => return Ok(empty_page()),
            None => None,
        };
        let by_location = album.is_some() || artist.is_some();
        let filter = query.filter.as_deref().and_then(fts_expression);
        let from = if by_location {
            LOCATION_FROM
        } else {
            TRACK_FROM
        };
        let connection = self.reader();
        let genres = match genre_scope(&connection, &query.genres)? {
            GenreScope::Any => None,
            GenreScope::Texts(texts) => Some(texts),
            GenreScope::Unknown => return Ok(empty_page()),
        };
        let from = format!("{from} AND {}", has_genre("l.genre"));
        let scope: [(&str, &dyn ToSql); 4] = [
            (":album", &album),
            (":artist", &artist),
            (":filter", &filter),
            (":genres", &genres),
        ];
        let total = count_rows(&connection, &format!("SELECT COUNT(*) {from}"), &scope)?;
        let limit = i64::from(query.page.limit);
        let offset = i64::from(query.page.offset);
        let sql = format!(
            "SELECT l.id {from} ORDER BY {} LIMIT :limit OFFSET :offset",
            track_order(query.sort, query.direction)
        );
        let mut params = scope.to_vec();
        params.push((":limit", &limit));
        params.push((":offset", &offset));
        let locations = collect_rows(&connection, &sql, &params, |row| row.get::<_, i64>(0))?;
        let items = summaries_at(&connection, &locations)?;
        Ok(Paged {
            items,
            total: page_total(total),
        })
    }

    /// An album with its copies in playing order: disc, then track number,
    /// then the file path. `None` for an album the index does not know.
    pub fn album_detail(&self, album: &AlbumRef) -> Result<Option<AlbumDetail>, Error> {
        if album.source() != LOCAL_SOURCE_KEY {
            return Ok(None);
        }
        let connection = self.reader();
        let Some(summary) = album_summary(&connection, album.id())? else {
            return Ok(None);
        };
        let locations = collect_rows(
            &connection,
            "SELECT l.id FROM locations l
             WHERE l.album_id = :album AND l.track_id IS NOT NULL
             ORDER BY l.disc_number IS NULL, l.disc_number,
                      l.track_number IS NULL, l.track_number,
                      l.volume_id, l.root_path, l.relative_path",
            &[(":album", &album.id())],
            |row| row.get::<_, i64>(0),
        )?;
        let tracks = summaries_at(&connection, &locations)?;
        Ok(Some(AlbumDetail {
            album: summary,
            tracks,
        }))
    }

    /// An artist and the albums they are the album artist of, by title, with the
    /// albums that have no album artist and only them as track artist (UP-D5).
    /// `None` for an artist the index does not know.
    pub fn artist_detail(&self, artist: &ArtistRef) -> Result<Option<ArtistDetail>, Error> {
        if artist.source() != LOCAL_SOURCE_KEY {
            return Ok(None);
        }
        let connection = self.reader();
        let Some(summary) = artist_summary(&connection, artist.id())? else {
            return Ok(None);
        };
        let album_ids = collect_rows(
            &connection,
            &format!(
                "SELECT a.id FROM albums a
                 WHERE EXISTS (SELECT 1 FROM location_artists la
                     JOIN locations l ON l.id = la.location_id
                     WHERE la.artist_id = :artist AND la.role = 'album_artist'
                       AND l.album_id = a.id AND l.track_id IS NOT NULL)
                    OR ({NO_ALBUM_ARTIST} AND {SOLE_ARTIST} = :artist)
                 ORDER BY a.title COLLATE NOCASE, a.id"
            ),
            &[(":artist", &artist.id())],
            |row| row.get::<_, String>(0),
        )?;
        let mut albums = Vec::with_capacity(album_ids.len());
        for id in album_ids {
            if let Some(album) = album_summary(&connection, &id)? {
                albums.push(album);
            }
        }
        Ok(Some(ArtistDetail {
            artist: summary,
            albums,
        }))
    }

    /// The library's genres by name without case, a value that lists several counting as each
    /// of them; with `within`, what goes with those (`index::genres`).
    pub fn genres(&self, within: &[String]) -> Result<Vec<GenreHit>, Error> {
        let connection = self.reader();
        let artists = collect_rows(&connection, GENRE_ARTISTS, &[], |row| {
            Ok(ArtistRow {
                text: row.get(0)?,
                artist: row.get(1)?,
            })
        })?;
        Ok(Genres::read(&connection)?
            .with_artists(artists)
            .hits(within))
    }

    /// One page of a folder under `root`: its subfolders by name, then its
    /// files by name. `folder` is the folder's path below the root (`""` for
    /// the root itself).
    pub fn folder_page(
        &self,
        root: &LibraryRoot,
        folder: &str,
        page: Page,
    ) -> Result<Paged<FolderItem>, Error> {
        let prefix = if folder.is_empty() {
            String::new()
        } else {
            format!("{folder}/")
        };
        // Every relative path under `prefix` sorts between `prefix` and the
        // same text with its final `/` replaced by `0` (the next byte), so the
        // unique index on (volume, root, relative path) serves the range.
        let upper = (!prefix.is_empty()).then(|| format!("{}0", &prefix[..prefix.len() - 1]));
        let skip = i64::try_from(prefix.chars().count() + 1).unwrap_or(i64::MAX);
        let volume = root.volume.as_str();
        let root_path = root.path_in_volume.as_str();
        let connection = self.reader();
        let scope: [(&str, &dyn ToSql); 5] = [
            (":volume", &volume),
            (":root", &root_path),
            (":lower", &prefix),
            (":upper", &upper),
            (":skip", &skip),
        ];
        let folder_count = count_rows(
            &connection,
            &format!("SELECT COUNT(*) FROM ({FOLDER_NAMES} GROUP BY name)"),
            &scope,
        )?;
        let file_count = count_rows(&connection, &format!("SELECT COUNT(*) {FILES}"), &scope)?;
        let offset = u64::from(page.offset);
        let limit = u64::from(page.limit);
        let mut items = Vec::new();

        let folder_take = folder_count.saturating_sub(offset).min(limit);
        if folder_take > 0 {
            let take = i64::try_from(folder_take).unwrap_or(i64::MAX);
            let start = i64::try_from(offset).unwrap_or(i64::MAX);
            let mut params = scope.to_vec();
            params.push((":limit", &take));
            params.push((":offset", &start));
            let names = collect_rows(
                &connection,
                &format!(
                    "{FOLDER_NAMES} GROUP BY name
                     ORDER BY name COLLATE NOCASE, name LIMIT :limit OFFSET :offset"
                ),
                &params,
                |row| row.get::<_, String>(0),
            )?;
            for name in names {
                let path = if folder.is_empty() {
                    name.clone()
                } else {
                    format!("{folder}/{name}")
                };
                let stats = folder_stats(&connection, root, &path)?;
                items.push(FolderItem::Folder { name, path, stats });
            }
        }

        let remaining = limit - folder_take;
        let file_offset = offset.saturating_sub(folder_count);
        if remaining > 0 && file_offset < file_count {
            let take = i64::try_from(remaining).unwrap_or(i64::MAX);
            let start = i64::try_from(file_offset).unwrap_or(i64::MAX);
            let mut params = scope.to_vec();
            params.push((":limit", &take));
            params.push((":offset", &start));
            let locations = collect_rows(
                &connection,
                &format!(
                    "SELECT l.id {FILES} ORDER BY l.relative_path COLLATE NOCASE, l.id
                     LIMIT :limit OFFSET :offset"
                ),
                &params,
                |row| row.get::<_, i64>(0),
            )?;
            let tracks = summaries_at(&connection, &locations)?;
            items.extend(tracks.into_iter().map(FolderItem::Track));
        }

        Ok(Paged {
            items,
            total: page_total(folder_count.saturating_add(file_count)),
        })
    }

    /// What a folder under `root` holds, its subfolders included (`""` is the
    /// root itself).
    pub fn folder_stats(&self, root: &LibraryRoot, folder: &str) -> Result<FolderStats, Error> {
        Ok(folder_stats(&self.reader(), root, folder)?)
    }

    /// The summaries of `tracks`, in order: each from its primary copy, `None`
    /// for a ref the index does not know.
    pub fn track_summaries(&self, tracks: &[TrackRef]) -> Result<Vec<Option<TrackSummary>>, Error> {
        let connection = self.reader();
        let mut out = Vec::with_capacity(tracks.len());
        for track in tracks {
            out.push(primary_summary(&connection, track)?);
        }
        Ok(out)
    }

    /// The best `limit` hits for `text` (V2-D11): tracks, then the albums and
    /// artists those tracks belong to, each list ranked by FTS relevance and
    /// capped at `limit`. Text with no word in it finds nothing. The genres whose name
    /// has the text come with how many tracks they have, not with the tracks: a word like
    /// "rock" can be in most of a library's genres.
    ///
    /// When nothing has the text, the hits are those for the name closest to it, and
    /// `corrected` says so (`index::closest`).
    pub fn search_hits(&self, text: &str, limit: u32) -> Result<SearchHits, Error> {
        let cap = usize::try_from(limit).unwrap_or(usize::MAX);
        let connection = self.reader();
        let hits = hits_for(&connection, text, cap)?;
        if cap == 0 || !hits.tracks.is_empty() || !hits.genres.is_empty() {
            return Ok(hits);
        }
        let mut names = collect_rows(&connection, SEARCH_NAMES, &[], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, u32>(1)?))
        })?;
        names.extend(Genres::read(&connection)?.names());
        let rows = names.iter().map(|(name, rows)| (name.as_str(), *rows));
        let Some(meant) = closest(text, rows) else {
            return Ok(hits);
        };
        let found = hits_for(&connection, meant, cap)?;
        if found.tracks.is_empty() && found.genres.is_empty() {
            return Ok(hits);
        }
        Ok(SearchHits {
            corrected: Some(meant.to_owned()),
            ..found
        })
    }
}

/// `FROM` and `WHERE` of a folder's subfolder names: the names are the first
/// path segment below `prefix` of every file that lies deeper than the folder.
const FOLDER_NAMES: &str = "SELECT name FROM (
        SELECT substr(rest, 1, instr(rest, '/') - 1) AS name
        FROM (SELECT substr(relative_path, :skip) AS rest FROM locations
              WHERE volume_id = :volume AND root_path = :root
                AND relative_path >= :lower
                AND (:upper IS NULL OR relative_path < :upper))
        WHERE instr(rest, '/') > 0)";

/// What a folder holds, its subfolders included (the Folders page): the keyed files,
/// their total length, and the album when every file is on the same one. The range is
/// the folder's (`:lower`, `:upper`), as in [`FILES`]. Its images are [`FOLDER_ART`].
const FOLDER_STATS: &str = "SELECT COUNT(*), COALESCE(SUM(t.duration_ms), 0),
        CASE WHEN COUNT(DISTINCT l.album_id) = 1 AND COUNT(l.album_id) = COUNT(*)
             THEN MIN(l.album_id) END
    FROM locations l JOIN tracks t ON t.id = l.track_id
    WHERE l.volume_id = :volume AND l.root_path = :root
      AND l.relative_path >= :lower
      AND (:upper IS NULL OR l.relative_path < :upper)";

/// A folder's four most used images (its subfolders included), on most files first:
/// the first is its picture, all four its collage (UP plan T5).
const FOLDER_ART: &str = "SELECT a.art_id FROM locations a
    WHERE a.volume_id = :volume AND a.root_path = :root AND a.track_id IS NOT NULL
      AND a.art_id IS NOT NULL AND a.relative_path >= :lower
      AND (:upper IS NULL OR a.relative_path < :upper)
    GROUP BY a.art_id ORDER BY COUNT(*) DESC, a.art_id LIMIT 4";

/// `FROM` and `WHERE` of a folder's files: the keyed locations directly in it.
const FILES: &str = "FROM locations l
    WHERE l.volume_id = :volume AND l.root_path = :root
      AND l.track_id IS NOT NULL
      AND l.relative_path >= :lower
      AND (:upper IS NULL OR l.relative_path < :upper)
      AND instr(substr(l.relative_path, :skip), '/') = 0";

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::audio_key::AudioKey;
    use crate::db::{self, Synchronous};
    use crate::index::{schema, KeyedLocation, LocationArt, NewLocation, OpenStatus};
    use crate::tags::{art_ref, FileTags};

    #[test]
    fn fts_quotes_every_term_and_prefixes_the_last() {
        assert_eq!(fts_expression("Voodoo").as_deref(), Some("\"Voodoo\"*"));
        assert_eq!(
            fts_expression("  The   Prodigy ").as_deref(),
            Some("\"The\" \"Prodigy\"*")
        );
    }

    #[test]
    fn fts_doubles_quotes_inside_a_term() {
        assert_eq!(
            fts_expression("say \"hi\"").as_deref(),
            Some("\"say\" \"\"\"hi\"\"\"*")
        );
    }

    #[test]
    fn fts_keeps_operators_as_literal_text() {
        assert_eq!(
            fts_expression("a* NEAR b - c:d AND NOT").as_deref(),
            Some("\"a*\" \"NEAR\" \"b\" \"c:d\" \"AND\" \"NOT\"*")
        );
    }

    #[test]
    fn fts_drops_terms_that_cannot_match_and_none_when_nothing_is_left() {
        assert_eq!(fts_expression("--- !!!"), None);
        assert_eq!(fts_expression("   "), None);
        assert_eq!(fts_expression(""), None);
        assert_eq!(
            fts_expression("ab !!! cd").as_deref(),
            Some("\"ab\" \"cd\"*")
        );
    }

    #[test]
    fn fts_drops_control_characters() {
        assert_eq!(fts_expression("a\u{0}b").as_deref(), Some("\"ab\"*"));
    }

    /// A fresh index in a temp folder; the artwork reads need real rows.
    fn open_index(name: &str) -> (Index, PathBuf) {
        let dir = crate::test_dirs::scratch_path(&format!("art-sources-{name}"));
        std::fs::create_dir_all(&dir).unwrap();
        let index = Index::open(dir.join("local.db")).unwrap().index;
        (index, dir)
    }

    fn art_root(path: &str) -> LibraryRoot {
        LibraryRoot {
            volume: VolumeId::from_stored("linux-uuid:00000000-0000-0000-0000-00000000000e"),
            path_in_volume: path.to_owned(),
            label: None,
        }
    }

    /// Indexes one file, with its image when it has one, and attaches its audio
    /// key, as a scan does.
    fn indexed_file(
        index: &Index,
        root: &LibraryRoot,
        name: &str,
        key: u128,
        art: Option<(ArtRef, ArtOrigin)>,
    ) {
        let location = LocationKey {
            root: root.clone(),
            relative_path: name.to_owned(),
        };
        let tags = FileTags {
            title: Some(name.to_owned()),
            ..FileTags::default()
        };
        index
            .add_location(NewLocation {
                location: location.clone(),
                size: 10,
                mtime: 1,
                tags: tags.clone(),
                art: art.map(|(art, origin)| LocationArt {
                    art,
                    origin,
                    size: 10,
                }),
            })
            .unwrap();
        index
            .attach_audio_key(KeyedLocation {
                location,
                key: AudioKey::Packets(key),
                tags,
            })
            .unwrap();
    }

    /// The Folders page's drive cards (UP plan T5): a folder's four most used images,
    /// most used first, make its collage; with fewer it has only its picture.
    #[test]
    fn a_folder_gives_its_four_most_used_images_for_a_collage() {
        let (index, dir) = open_index("folder-covers");
        let root = art_root("Music");
        let images: Vec<ArtRef> = (0..5u8).map(|n| art_ref(&[b'i', n])).collect();
        // Image n is on 5 - n files (image 4 on one), each file under its own album folder.
        let mut key = 0;
        for (n, image) in images.iter().enumerate() {
            for copy in 0..(5 - n) {
                key += 1;
                indexed_file(
                    &index,
                    &root,
                    &format!("Album {n}/{copy}.flac"),
                    key,
                    Some((image.clone(), ArtOrigin::Embedded)),
                );
            }
        }
        indexed_file(&index, &root, "Album 0/bare.flac", 99, None);

        let all = index.folder_stats(&root, "").unwrap();
        assert_eq!(all.art.as_ref(), Some(&images[0]));
        assert_eq!(
            all.covers,
            images[..4].to_vec(),
            "the four most used, most used first"
        );
        assert_eq!(all.tracks, 16);

        // One album's folder has one image: its picture, no collage.
        let one = index.folder_stats(&root, "Album 2").unwrap();
        assert_eq!(one.art.as_ref(), Some(&images[2]));
        assert!(one.covers.is_empty());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn art_sources_list_the_primary_copies_first_then_by_path() {
        let (index, dir) = open_index("order");
        let a = art_root("Music/A");
        let b = art_root("Music/B");
        let cover = art_ref(b"cover");
        // One track in two copies: its primary copy is the first by path.
        indexed_file(
            &index,
            &b,
            "one.flac",
            1,
            Some((cover.clone(), ArtOrigin::Embedded)),
        );
        indexed_file(
            &index,
            &a,
            "one.flac",
            1,
            Some((cover.clone(), ArtOrigin::Embedded)),
        );
        indexed_file(
            &index,
            &a,
            "other.flac",
            2,
            Some((cover.clone(), ArtOrigin::Folder)),
        );
        indexed_file(
            &index,
            &a,
            "plain.flac",
            3,
            Some((art_ref(b"other"), ArtOrigin::Embedded)),
        );

        let found: Vec<(String, String, Option<ArtOrigin>, bool)> = index
            .art_sources(&cover, 10)
            .unwrap()
            .into_iter()
            .map(|location| {
                (
                    location.root.path_in_volume,
                    location.relative_path,
                    location.art_origin,
                    location.primary,
                )
            })
            .collect();
        assert_eq!(
            found,
            vec![
                (
                    "Music/A".to_owned(),
                    "one.flac".to_owned(),
                    Some(ArtOrigin::Embedded),
                    true
                ),
                (
                    "Music/A".to_owned(),
                    "other.flac".to_owned(),
                    Some(ArtOrigin::Folder),
                    true
                ),
                (
                    "Music/B".to_owned(),
                    "one.flac".to_owned(),
                    Some(ArtOrigin::Embedded),
                    false
                ),
            ]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Build 1's `local.db` predates the cover index. This build migrates such a file
    /// in place, and then the cover lookup searches the index rather than scanning
    /// `locations`.
    #[test]
    fn a_version_one_file_migrates_and_the_cover_lookup_uses_the_index() {
        let dir = crate::test_dirs::scratch_path("art-index");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("local.db");

        // Build 1's schema: this build's writer with its first migration only.
        match db::Writer::spawn(db::Database::new(
            &path,
            &schema::MIGRATIONS[..1],
            Synchronous::Normal,
        ))
        .unwrap()
        {
            db::OpenOutcome::Ready(writer) => drop(writer),
            other => panic!("expected a new file, got {other:?}"),
        }

        // The plan of the cover query, for this file's schema.
        let plan_of = |connection: &Connection| -> Vec<String> {
            let mut statement = connection
                .prepare(&format!("EXPLAIN QUERY PLAN {ART_SOURCES}"))
                .unwrap();
            statement
                .query_map(named_params! { ":art": "a", ":limit": 8_i64 }, |row| {
                    row.get::<_, String>(3)
                })
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        // The control: build 1's schema has no index, so the query scans `locations`.
        let before = plan_of(&Connection::open(&path).unwrap());
        assert!(
            before.iter().any(|step| step.starts_with("SCAN")),
            "{before:?}"
        );

        let opened = Index::open(path.clone()).unwrap();
        assert_eq!(opened.status, OpenStatus::Ready, "migrated, not rebuilt");
        drop(opened);

        let connection = Connection::open(&path).unwrap();
        let version: i64 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(
            version,
            current_version(),
            "migrated to the build's version"
        );
        let indexes: i64 = connection
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name = 'locations_art'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(indexes, 1);

        let plan = plan_of(&connection);
        assert!(
            plan.iter()
                .any(|step| step.contains("USING INDEX locations_art")),
            "{plan:?}"
        );
        assert!(
            plan.iter().all(|step| !step.starts_with("SCAN")),
            "no step scans a table: {plan:?}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The schema version this build writes.
    fn current_version() -> i64 {
        i64::from(schema::MIGRATIONS.last().expect("a migration").version)
    }

    /// A `local.db` of schema version 2 (before the added time) migrates in place: its
    /// rows stay, `added_at` is empty until a scan fills it, and the shelves read the
    /// file's modification time meanwhile (M6 T44).
    #[test]
    fn a_version_two_file_migrates_to_the_added_time_without_losing_a_row() {
        let dir = crate::test_dirs::scratch_path("added-v2");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("local.db");

        match db::Writer::spawn(db::Database::new(
            &path,
            &schema::MIGRATIONS[..2],
            Synchronous::Normal,
        ))
        .unwrap()
        {
            db::OpenOutcome::Ready(writer) => {
                writer
                    .submit(|connection| {
                        connection.execute_batch(
                            "INSERT INTO tracks (id, codec, duration_ms) VALUES ('t1', 'flac', 1000);
                             INSERT INTO locations (id, track_id, volume_id, root_path,
                                                    relative_path, size, mtime, title)
                             VALUES (1, 't1', 'v', 'Music', 'one.flac', 10,
                                     1700000000123456789, 'One');
                             UPDATE tracks SET primary_location = 1 WHERE id = 't1';",
                        )
                    })
                    .unwrap();
                drop(writer);
            }
            other => panic!("expected a new file, got {other:?}"),
        }
        let before = Connection::open(&path).unwrap();
        let version: i64 = before
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, 2, "the control is a version 2 file");
        drop(before);

        let opened = Index::open(path.clone()).unwrap();
        assert_eq!(opened.status, OpenStatus::Ready, "migrated, not rebuilt");
        let index = opened.index;
        assert_eq!(index.counts().unwrap().tracks, 1);
        assert_eq!(index.counts().unwrap().locations, 1);

        let connection = Connection::open(&path).unwrap();
        let version: i64 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, current_version());
        let (title, added): (String, Option<i64>) = connection
            .query_row(
                "SELECT title, added_at FROM locations WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!((title.as_str(), added), ("One", None));
        let table: i64 = connection
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'track_added'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(table, 1);

        // Until a scan fills it, the unchanged check says so, without reading the file.
        let key = LocationKey {
            root: LibraryRoot {
                volume: VolumeId::from_stored("v"),
                path_in_volume: "Music".to_owned(),
                label: None,
            },
            relative_path: "one.flac".to_owned(),
        };
        let found = index
            .unchanged(&key, 10, 1_700_000_000_123_456_789)
            .unwrap()
            .expect("the row is unchanged");
        assert!(!found.has_added_time);
        assert_eq!(
            index
                .note_added(vec![(key.clone(), 1_700_000_000)])
                .unwrap(),
            1
        );
        let found = index
            .unchanged(&key, 10, 1_700_000_000_123_456_789)
            .unwrap()
            .expect("the row is unchanged");
        assert!(found.has_added_time);
        // Every handle on the file goes first: Windows does not delete an open file.
        drop(connection);
        drop(index);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What build 1 does with a file that a later build wrote: `Writer::spawn` reports it
    /// as newer and changes nothing. `Index::open` then renames it aside and rebuilds the
    /// index, as it does for any newer file (V2-D31).
    #[test]
    fn build_one_reports_a_later_file_as_newer_and_leaves_it_as_it_is() {
        let dir = std::env::temp_dir().join(format!("oxitide-art-newer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("local.db");
        drop(Index::open(path.clone()).unwrap());

        let outcome = db::Writer::spawn(db::Database::new(
            &path,
            &schema::MIGRATIONS[..1],
            Synchronous::Normal,
        ))
        .unwrap();
        match outcome {
            db::OpenOutcome::Newer { found, supported } => {
                assert_eq!((i64::from(found), supported), (current_version(), 1));
            }
            other => panic!("expected Newer, got {other:?}"),
        }
        let connection = Connection::open(&path).unwrap();
        let version: i64 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(
            version,
            current_version(),
            "the newer file keeps its version"
        );
        drop(connection);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn art_sources_skip_unavailable_copies_other_images_and_honour_the_limit() {
        let (index, dir) = open_index("filter");
        let a = art_root("Music/A");
        let b = art_root("Music/B");
        let cover = art_ref(b"cover");
        indexed_file(
            &index,
            &a,
            "one.flac",
            1,
            Some((cover.clone(), ArtOrigin::Embedded)),
        );
        indexed_file(
            &index,
            &b,
            "one.flac",
            1,
            Some((cover.clone(), ArtOrigin::Embedded)),
        );
        indexed_file(
            &index,
            &b,
            "two.flac",
            2,
            Some((cover.clone(), ArtOrigin::Folder)),
        );
        index.set_root_available(&b, false).unwrap();

        let found = index.art_sources(&cover, 10).unwrap();
        assert_eq!(found.len(), 1, "the copies under B are unavailable");
        assert_eq!(found[0].root.path_in_volume, "Music/A");
        assert!(index.art_sources(&cover, 0).unwrap().is_empty());
        assert!(index
            .art_sources(&art_ref(b"absent"), 10)
            .unwrap()
            .is_empty());
        let tidal = ArtRef::parse("tidal:0f8fad5b-d9cb-469f-a165-70867728950e").unwrap();
        assert!(index.art_sources(&tidal, 10).unwrap().is_empty());

        index.set_root_available(&b, true).unwrap();
        assert_eq!(index.art_sources(&cover, 10).unwrap().len(), 3);
        assert_eq!(index.art_sources(&cover, 2).unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }
}
