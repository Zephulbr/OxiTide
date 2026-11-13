//! Reads over the Local index: a track with its locations, an album's
//! locations, the unchanged-file check and row counts.
//!
//! These are the reads the write path's tests need; library browsing and
//! search get their own queries in a later task.

use std::time::Duration;

use oxitide_core::{AlbumRef, ArtRef, ArtistRef, AudioFormat, Ref, RefKind, ReplayGain, TrackRef};
use rusqlite::{named_params, types::Type, OptionalExtension};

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
    /// from another source).
    pub fn track(&self, track: &TrackRef) -> Result<Option<LocalTrack>, Error> {
        if track.source() != LOCAL_SOURCE_KEY {
            return Ok(None);
        }
        let connection = self.reader();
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
                "SELECT track_id, available FROM locations
                 WHERE volume_id = :volume_id AND root_path = :root_path
                   AND relative_path = :relative_path AND size = :size AND mtime = :mtime",
                named_params! {
                    ":volume_id": location.root.volume.as_str(),
                    ":root_path": location.root.path_in_volume,
                    ":relative_path": location.relative_path,
                    ":size": i64::try_from(size).unwrap_or(i64::MAX),
                    ":mtime": mtime,
                },
                |row| Ok((row.get::<_, Option<String>>(0)?, row.get::<_, bool>(1)?)),
            )
            .optional()?;
        row.map(|(track_id, available)| {
            Ok(ExistingFile {
                track: track_id
                    .map(|id| TrackRef::new(LOCAL_SOURCE_KEY, &id))
                    .transpose()?,
                available,
            })
        })
        .transpose()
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
