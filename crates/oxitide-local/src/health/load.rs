//! Reading the rows the checks need: one per track, from its primary location, with the
//! track artists it credits. Two bulk queries in one read transaction.

use std::collections::HashMap;

use oxitide_core::{AlbumRef, ArtRef, TrackRef};
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior};

use super::names::loose;
use super::{CoverNow, FileTags};
use crate::audio_key::LOCAL_SOURCE_KEY;
use crate::index::ArtOrigin;

/// One track artist a file credits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Credit {
    /// The artist's id (the normalised grouping key's hash).
    pub artist: String,
    /// The name as the file spells it.
    pub name: String,
}

/// One track as the checks see it: the tags of its primary location.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct File {
    /// The audio key id, the part of the ref after `local:`.
    pub track: String,
    pub volume: String,
    pub root: String,
    pub path: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album_id: Option<String>,
    pub album_title: Option<String>,
    pub album_artist: Option<String>,
    pub track_number: Option<u32>,
    pub track_total: Option<u32>,
    pub disc_number: Option<u32>,
    pub disc_total: Option<u32>,
    pub year: Option<u32>,
    pub genres: Vec<String>,
    /// The index has a cover for the file (embedded or from its folder).
    pub has_art: bool,
    /// The cover's id (`tags::art_ref`'s).
    pub art: Option<String>,
    /// The cover is the folder's image.
    pub art_from_folder: bool,
    /// The file marks its album as a compilation.
    pub compilation: bool,
    pub credits: Vec<Credit>,
}

impl File {
    /// The audio key is a `meta:` key (V2-D32): the editor refuses the file.
    pub fn is_meta(&self) -> bool {
        self.track.starts_with('m')
    }

    pub fn track_ref(&self) -> TrackRef {
        TrackRef::new(LOCAL_SOURCE_KEY, &self.track)
            .expect("the local source key and an audio key id are always a valid ref")
    }

    /// The disc a file counts on: a file with no disc number is on disc 1.
    pub fn disc(&self) -> u32 {
        self.disc_number.unwrap_or(1)
    }

    pub fn art_ref(&self) -> Option<ArtRef> {
        ArtRef::new(LOCAL_SOURCE_KEY, self.art.as_deref()?).ok()
    }

    pub fn now(&self) -> FileTags {
        let text = |value: Option<&str>| value.map(|value| value.trim().to_owned());
        FileTags {
            track: self.track_ref(),
            editable: !self.is_meta(),
            file_name: self.file_name().to_owned(),
            title: text(self.title_text()),
            artists: self.credits.iter().map(|c| c.name.clone()).collect(),
            album: text(self.album_title_text()),
            album_ref: self
                .album_id
                .as_deref()
                .and_then(|id| AlbumRef::new(LOCAL_SOURCE_KEY, id).ok()),
            album_artist: text(self.album_artist_text()),
            track_number: self.track_number,
            track_total: self.track_total,
            disc_number: self.disc_number,
            disc_total: self.disc_total,
            year: self.year,
            genres: self.genres.clone(),
            compilation: self.compilation,
            art: self.art_ref(),
            cover: match (self.has_art, self.art_from_folder) {
                (false, _) => CoverNow::None,
                (true, true) => CoverNow::Folder,
                (true, false) => CoverNow::Embedded,
            },
        }
    }

    /// The folder part of the path, `""` for a file directly in the root.
    pub fn folder(&self) -> &str {
        self.path.rsplit_once('/').map_or("", |(folder, _)| folder)
    }

    /// The file's name.
    pub fn file_name(&self) -> &str {
        self.path
            .rsplit_once('/')
            .map_or(&self.path, |(_, name)| name)
    }

    /// The folder as one key: the volume, the root and the path below it.
    pub fn folder_key(&self) -> String {
        format!("{}\u{1f}{}\u{1f}{}", self.volume, self.root, self.folder())
    }

    pub fn title_text(&self) -> Option<&str> {
        present(&self.title)
    }

    pub fn artist_text(&self) -> Option<&str> {
        present(&self.artist)
    }

    pub fn album_title_text(&self) -> Option<&str> {
        present(&self.album_title)
    }

    pub fn album_artist_text(&self) -> Option<&str> {
        present(&self.album_artist)
    }

    /// The album artist without its spelling ([`loose`]), `""` when there is none.
    pub fn album_artist_loose(&self) -> String {
        self.album_artist_text().map(loose).unwrap_or_default()
    }

    /// Who a row says the album is by: the album artist, else the first track artist.
    pub fn by(&self) -> Option<&str> {
        self.album_artist_text()
            .or_else(|| self.credits.first().map(|credit| credit.name.as_str()))
    }

    /// The first track artist without its spelling.
    pub fn first_artist(&self) -> Option<String> {
        self.credits
            .first()
            .map(|credit| loose(&credit.name))
            .filter(|name| !name.is_empty())
    }
}

/// The text of an optional field, `None` when it is missing or only spaces.
fn present(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|text| !text.trim().is_empty())
}

/// The columns [`file`] reads, by position.
const FILE_SQL: &str =
    "SELECT l.id, l.track_id, l.volume_id, l.root_path, l.relative_path, l.title,
        l.artist, l.album_id, l.album_title, l.album_artist, l.track_number,
        l.track_total, l.disc_number, l.disc_total, l.year, l.genre,
        l.art_id, l.art_origin, l.compilation
    FROM tracks t JOIN locations l ON l.id = t.primary_location";

/// One row of [`FILE_SQL`]: the location's id and its file, without the credits.
fn file(row: &Row<'_>) -> rusqlite::Result<(i64, File)> {
    let art: Option<String> = row.get(16)?;
    let origin: Option<String> = row.get(17)?;
    Ok((
        row.get(0)?,
        File {
            track: row.get(1)?,
            volume: row.get(2)?,
            root: row.get(3)?,
            path: row.get(4)?,
            title: row.get(5)?,
            artist: row.get(6)?,
            album_id: row.get(7)?,
            album_title: row.get(8)?,
            album_artist: row.get(9)?,
            track_number: row.get(10)?,
            track_total: row.get(11)?,
            disc_number: row.get(12)?,
            disc_total: row.get(13)?,
            year: row.get(14)?,
            genres: split_genres(row.get::<_, Option<String>>(15)?),
            has_art: art.is_some(),
            art,
            art_from_folder: origin.as_deref().and_then(ArtOrigin::from_stored)
                == Some(ArtOrigin::Folder),
            compilation: row.get(18)?,
            credits: Vec::new(),
        },
    ))
}

/// The files of `tracks` (audio key ids), in that order; one that is not in the index is
/// left out.
pub(super) fn read_some<'t>(
    connection: &mut Connection,
    tracks: impl IntoIterator<Item = &'t str>,
) -> rusqlite::Result<Vec<File>> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Deferred)?;
    let mut files = Vec::new();
    {
        let mut rows = transaction.prepare(&format!("{FILE_SQL} WHERE t.id = ?1"))?;
        let mut credits = transaction.prepare(
            "SELECT artist_id, name FROM location_artists
             WHERE location_id = ?1 AND role = 'artist' ORDER BY position",
        )?;
        for track in tracks {
            let Some((location, mut found)) = rows.query_row([track], file).optional()? else {
                continue;
            };
            found.credits = credits
                .query_map([location], |row| {
                    Ok(Credit {
                        artist: row.get(0)?,
                        name: row.get(1)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            files.push(found);
        }
    }
    transaction.finish()?;
    Ok(files)
}

/// Every track's primary location, with its credits, in one read transaction.
pub(super) fn read(connection: &mut Connection) -> rusqlite::Result<Vec<File>> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Deferred)?;
    let mut files: Vec<File> = Vec::new();
    let mut by_location: HashMap<i64, usize> = HashMap::new();
    {
        let mut statement = transaction.prepare(FILE_SQL)?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let (location, found) = file(row)?;
            by_location.insert(location, files.len());
            files.push(found);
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
                files[at].credits.push(Credit {
                    artist: row.get(1)?,
                    name: row.get(2)?,
                });
            }
        }
    }
    transaction.finish()?;
    Ok(files)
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
