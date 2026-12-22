//! The read behind the rule-based local mixes (V2-D15, M6 T44): one row per track, from
//! its primary location, with what the shelves group by (the added time, album, year,
//! genres, credited artists, cover).
//!
//! Nothing here decides a shelf: the app's `mixes::rules` are pure functions over these
//! rows. [`read`] opens its **own** read-only connection, so the library views' reader is
//! never held, reads in one transaction (a scan may be writing) with two bulk queries and
//! returns plain data. Blocking: call it from a plain thread, never an async runtime
//! thread (V2-D23). It reads every track's primary copy whether or not its drive is
//! connected: a mix names tracks, and the row a mix's page returns carries `available`.
//!
//! Nothing here logs a tag value.

use std::collections::HashMap;

use oxitide_core::ArtRef;
use rusqlite::{OptionalExtension, TransactionBehavior};

use crate::index::{open_reader, Error, Index};

/// One credited track artist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MixArtist {
    /// The artist's id (the part of the ref after `local:`).
    pub id: String,
    /// The name as the file spells it.
    pub name: String,
}

/// One track as the shelves see it: the tags of its primary location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MixTrack {
    /// The audio key id (the part of the ref after `local:`).
    pub track: String,
    pub title: Option<String>,
    /// When the track was added, in Unix seconds: the earliest time any of its files was
    /// added (`track_added`), else the earliest `added_at` of its files, else the primary
    /// file's modification time (a row that no scan has filled yet).
    pub added_at: i64,
    /// The album id of the primary location.
    pub album: Option<String>,
    /// The album artist as the file spells it.
    pub album_artist: Option<String>,
    /// The file marks its album as a compilation, whose year is not its songs'.
    pub compilation: bool,
    pub disc_number: Option<u32>,
    pub track_number: Option<u32>,
    pub year: Option<u32>,
    /// The genres as the index splits them (V2-D29), in tag order.
    pub genres: Vec<String>,
    /// The credited track artists (role `artist`), in tag order.
    pub artists: Vec<MixArtist>,
    /// The cover's id (the part of the ref after `local:`), when the file has one.
    pub art: Option<String>,
}

/// Every track's row, ordered by track id. Blocking; see the module doc.
pub fn read(index: &Index) -> Result<Vec<MixTrack>, Error> {
    let mut connection = open_reader(index.path())?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Deferred)?;
    let mut tracks: Vec<MixTrack> = Vec::new();
    let mut by_location: HashMap<i64, usize> = HashMap::new();
    {
        let mut statement = transaction.prepare(
            "SELECT l.id, t.id,
                    COALESCE(ta.added_at,
                             (SELECT MIN(x.added_at) FROM locations x WHERE x.track_id = t.id),
                             l.mtime / 1000000000),
                    l.album_id, l.year, l.genre, l.art_id, l.disc_number, l.track_number,
                    l.title, l.album_artist, l.compilation
             FROM tracks t
             JOIN locations l ON l.id = t.primary_location
             LEFT JOIN track_added ta ON ta.track_id = t.id
             ORDER BY t.id",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            by_location.insert(row.get(0)?, tracks.len());
            tracks.push(MixTrack {
                track: row.get(1)?,
                title: row.get(9)?,
                added_at: row.get(2)?,
                album: row.get(3)?,
                album_artist: row.get(10)?,
                compilation: row.get(11)?,
                disc_number: row.get(7)?,
                track_number: row.get(8)?,
                year: row.get(4)?,
                genres: split_genres(row.get::<_, Option<String>>(5)?),
                artists: Vec::new(),
                art: row.get(6)?,
            });
        }
    }
    {
        let mut statement = transaction.prepare(
            "SELECT la.location_id, la.artist_id, la.name
             FROM location_artists la JOIN tracks t ON t.primary_location = la.location_id
             WHERE la.role = 'artist'
             ORDER BY la.location_id, la.position",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let location: i64 = row.get(0)?;
            if let Some(&at) = by_location.get(&location) {
                tracks[at].artists.push(MixArtist {
                    id: row.get(1)?,
                    name: row.get(2)?,
                });
            }
        }
    }
    transaction.finish()?;
    Ok(tracks)
}

/// The pictures looked up for `artists` (ids; V2-D44), the newest answer of each. An artist
/// with none is left out. Blocking, on its own read-only connection.
pub fn artist_pictures(index: &Index, artists: &[String]) -> Result<Vec<(String, ArtRef)>, Error> {
    let connection = open_reader(index.path())?;
    let mut statement = connection.prepare(
        "SELECT art_source, art_id FROM fetched_art
         WHERE kind = 'artist' AND subject = ?1 AND art_id IS NOT NULL
         ORDER BY checked_at DESC, service LIMIT 1",
    )?;
    let mut found = Vec::new();
    for artist in artists {
        let row: Option<(String, String)> = statement
            .query_row([artist], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        if let Some(art) = row.and_then(|(source, id)| ArtRef::new(&source, &id).ok()) {
            found.push((artist.clone(), art));
        }
    }
    Ok(found)
}

/// The stored genre text is `"; "`-joined (`write::genre_text`).
fn split_genres(text: Option<String>) -> Vec<String> {
    text.map(|text| {
        text.split("; ")
            .map(str::trim)
            .filter(|genre| !genre.is_empty())
            .map(str::to_owned)
            .collect()
    })
    .unwrap_or_default()
}

#[cfg(test)]
mod tests;
