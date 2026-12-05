//! Pictures looked up on a service for what the files lack (V2-D44): an artist's
//! picture, the cover of an album with no image. The lookups themselves are the
//! app's; the index lists what to look up, keeps what was found (or that nothing
//! was), and the browsing reads use a found picture where the files have none.

use std::collections::HashSet;

use oxitide_core::ArtRef;
use rusqlite::{named_params, OptionalExtension};

use super::{Error, Index};
use crate::audio_key::LOCAL_SOURCE_KEY;

/// How many album titles a wanted artist carries: enough to confirm a match by
/// overlap, few enough that a prolific artist stays one small read.
const ALBUMS_PER_ARTIST: i64 = 50;

/// What a looked-up picture stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FetchedKind {
    /// An artist's picture; the subject is the artist id.
    Artist,
    /// The cover of an album none of whose files has an image; the subject is the
    /// album id.
    Album,
}

impl FetchedKind {
    fn as_str(self) -> &'static str {
        match self {
            FetchedKind::Artist => "artist",
            FetchedKind::Album => "album",
        }
    }
}

/// The service a picture was looked up on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArtService {
    /// TIDAL's artist pictures, through the signed-in account.
    Tidal,
    /// MusicBrainz release groups and their Cover Art Archive front covers.
    MusicBrainz,
}

impl ArtService {
    pub fn as_str(self) -> &'static str {
        match self {
            ArtService::Tidal => "tidal",
            ArtService::MusicBrainz => "musicbrainz",
        }
    }
}

/// An artist with no looked-up picture yet: the id, the name to look up, and the
/// titles of albums they are credited on, to confirm a candidate by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WantedArtist {
    pub id: String,
    pub name: String,
    pub albums: Vec<String>,
}

/// An album none of whose files has an image, not looked up yet: its id, title,
/// and the artist to look it up under (its album artist, else the artist on most of
/// its tracks; `None` when it has neither).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WantedAlbum {
    pub id: String,
    pub title: String,
    pub artist: Option<String>,
}

/// One lookup's outcome, as it is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedArt {
    pub kind: FetchedKind,
    pub subject: String,
    pub service: ArtService,
    /// The picture, or `None` when the service had no match.
    pub art: Option<ArtRef>,
    pub matched_by: Option<String>,
    /// Seconds since the Unix epoch.
    pub checked_at: i64,
}

impl Index {
    /// Up to `limit` artists credited on a keyed track who have no picture from
    /// `service`: never looked up, or looked up without a match before
    /// `retry_before` (Unix seconds). Album artists come first, then by name.
    pub fn wanted_artists(
        &self,
        service: ArtService,
        retry_before: i64,
        limit: u32,
    ) -> Result<Vec<WantedArtist>, Error> {
        let connection = self.reader();
        let mut statement = connection.prepare_cached(
            "SELECT ar.id, ar.name FROM artists ar
             WHERE EXISTS (SELECT 1 FROM location_artists la
                     JOIN locations l ON l.id = la.location_id
                     WHERE la.artist_id = ar.id AND l.track_id IS NOT NULL)
               AND NOT EXISTS (SELECT 1 FROM fetched_art f
                     WHERE f.kind = 'artist' AND f.subject = ar.id AND f.service = :service
                       AND (f.art_id IS NOT NULL OR f.checked_at >= :retry_before))
             ORDER BY NOT EXISTS (SELECT 1 FROM location_artists la
                         JOIN locations l ON l.id = la.location_id
                         WHERE la.artist_id = ar.id AND la.role = 'album_artist'
                           AND l.track_id IS NOT NULL),
                      ar.name COLLATE NOCASE, ar.id
             LIMIT :limit",
        )?;
        let artists = statement
            .query_map(
                named_params! {
                    ":service": service.as_str(),
                    ":retry_before": retry_before,
                    ":limit": i64::from(limit),
                },
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut albums = connection.prepare_cached(
            "SELECT l.album_title FROM location_artists la
             JOIN locations l ON l.id = la.location_id
             WHERE la.artist_id = :artist AND l.track_id IS NOT NULL
               AND l.album_title IS NOT NULL AND l.album_title <> ''
             GROUP BY l.album_title
             ORDER BY MAX(la.role = 'album_artist') DESC, COUNT(*) DESC, l.album_title
             LIMIT :limit",
        )?;
        artists
            .into_iter()
            .map(|(id, name)| {
                let titles = albums
                    .query_map(
                        named_params! { ":artist": id, ":limit": ALBUMS_PER_ARTIST },
                        |row| row.get::<_, String>(0),
                    )?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(WantedArtist {
                    id,
                    name,
                    albums: titles,
                })
            })
            .collect()
    }

    /// Up to `limit` albums with a keyed track and no image on any of them that have
    /// no cover from `service`: never looked up, or looked up without a match before
    /// `retry_before` (Unix seconds). By title.
    pub fn wanted_albums(
        &self,
        service: ArtService,
        retry_before: i64,
        limit: u32,
    ) -> Result<Vec<WantedAlbum>, Error> {
        let connection = self.reader();
        let mut statement = connection.prepare_cached(
            "SELECT a.id, a.title, a.album_artist,
                (SELECT l.artist FROM locations l
                 WHERE l.album_id = a.id AND l.track_id IS NOT NULL
                   AND l.artist IS NOT NULL AND l.artist <> ''
                 GROUP BY l.artist ORDER BY COUNT(*) DESC, l.artist LIMIT 1)
             FROM albums a
             WHERE EXISTS (SELECT 1 FROM locations k
                     WHERE k.album_id = a.id AND k.track_id IS NOT NULL)
               AND NOT EXISTS (SELECT 1 FROM locations k
                     WHERE k.album_id = a.id AND k.track_id IS NOT NULL
                       AND k.art_id IS NOT NULL)
               AND NOT EXISTS (SELECT 1 FROM fetched_art f
                     WHERE f.kind = 'album' AND f.subject = a.id AND f.service = :service
                       AND (f.art_id IS NOT NULL OR f.checked_at >= :retry_before))
             ORDER BY a.title COLLATE NOCASE, a.id
             LIMIT :limit",
        )?;
        let albums = statement
            .query_map(
                named_params! {
                    ":service": service.as_str(),
                    ":retry_before": retry_before,
                    ":limit": i64::from(limit),
                },
                |row| {
                    let album_artist: Option<String> = row.get(2)?;
                    let track_artist: Option<String> = row.get(3)?;
                    Ok(WantedAlbum {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        artist: album_artist
                            .filter(|name| !name.trim().is_empty())
                            .or(track_artist),
                    })
                },
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(albums)
    }

    /// Keeps one lookup's outcome, replacing what that service said before.
    pub fn record_fetched_art(&self, fetched: FetchedArt) -> Result<(), Error> {
        self.writer()
            .submit(move |connection| {
                connection
                    .prepare_cached(
                        "INSERT INTO fetched_art
                             (kind, subject, service, art_source, art_id, matched_by, checked_at)
                         VALUES (:kind, :subject, :service, :art_source, :art_id, :matched_by,
                                 :checked_at)
                         ON CONFLICT(kind, subject, service) DO UPDATE SET
                             art_source = excluded.art_source,
                             art_id = excluded.art_id,
                             matched_by = excluded.matched_by,
                             checked_at = excluded.checked_at",
                    )?
                    .execute(named_params! {
                        ":kind": fetched.kind.as_str(),
                        ":subject": fetched.subject,
                        ":service": fetched.service.as_str(),
                        ":art_source": fetched.art.as_ref().map(ArtRef::source),
                        ":art_id": fetched.art.as_ref().map(ArtRef::id),
                        ":matched_by": fetched.matched_by,
                        ":checked_at": fetched.checked_at,
                    })?;
                Ok(())
            })
            .map_err(Error::from)
    }

    /// Forgets everything `service` found and did not find: turning a service off
    /// takes its pictures away. Returns how many rows went.
    pub fn forget_fetched_art(&self, service: ArtService) -> Result<usize, Error> {
        self.writer()
            .submit(move |connection| {
                connection
                    .prepare_cached("DELETE FROM fetched_art WHERE service = :service")?
                    .execute(named_params! { ":service": service.as_str() })
            })
            .map_err(Error::from)
    }

    /// The ids of the downloaded images a row still names (`local` refs): what the
    /// image store must keep.
    pub fn fetched_images(&self) -> Result<HashSet<String>, Error> {
        let connection = self.reader();
        let mut statement = connection
            .prepare_cached("SELECT DISTINCT art_id FROM fetched_art WHERE art_source = :local")?;
        let ids = statement
            .query_map(named_params! { ":local": LOCAL_SOURCE_KEY }, |row| {
                row.get::<_, String>(0)
            })?
            .collect::<rusqlite::Result<HashSet<_>>>()?;
        Ok(ids)
    }

    /// What `service` said about `subject`, if it was asked.
    pub fn fetched_art(
        &self,
        kind: FetchedKind,
        subject: &str,
        service: ArtService,
    ) -> Result<Option<FetchedArt>, Error> {
        let connection = self.reader();
        let row = connection
            .query_row(
                "SELECT art_source, art_id, matched_by, checked_at FROM fetched_art
                 WHERE kind = :kind AND subject = :subject AND service = :service",
                named_params! {
                    ":kind": kind.as_str(),
                    ":subject": subject,
                    ":service": service.as_str(),
                },
                |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                },
            )
            .optional()?;
        let Some((source, id, matched_by, checked_at)) = row else {
            return Ok(None);
        };
        let art = match (source, id) {
            (Some(source), Some(id)) => Some(ArtRef::new(&source, &id)?),
            _ => None,
        };
        Ok(Some(FetchedArt {
            kind,
            subject: subject.to_owned(),
            service,
            art,
            matched_by,
            checked_at,
        }))
    }
}
