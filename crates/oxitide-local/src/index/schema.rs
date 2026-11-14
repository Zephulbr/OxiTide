//! The `local.db` schema (V2-D29, revised for V2-D6).
//!
//! Every id column holds the id part of a local ref, never the `local:`
//! prefix and never an integer rowid: `tracks.id` is an audio key id,
//! `albums.id` and `artists.id` come from `tags::album_ref` /
//! `tags::artist_ref`, and `art.id` from `tags::art_ref`. A rebuilt index
//! therefore produces the same refs (V2-D6, V2-D31).
//!
//! `locations.id` is the one internal integer. It orders files, names the FTS
//! row and is the primary-location pointer's target; it never leaves this
//! crate in a ref.
//!
//! Tags and credits belong to locations, not tracks (V2-D6): two files with
//! the same audio are one `tracks` row with two `locations` rows, each with its
//! own title, album, numbers and `location_artists` credits. `albums` and
//! `artists` keep only a display summary, recomputed from the current
//! locations so it is a function of the set of files, not of write history.

use crate::db::Migration;

pub(crate) const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        sql: V1,
    },
    Migration {
        version: 2,
        sql: V2,
    },
];

const V1: &str = r#"
CREATE TABLE albums (
    id TEXT PRIMARY KEY NOT NULL,
    title TEXT NOT NULL,
    album_artist TEXT,
    compilation INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE artists (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL
);

CREATE TABLE art (
    id TEXT PRIMARY KEY NOT NULL,
    origin TEXT NOT NULL,
    size INTEGER NOT NULL
);

CREATE TABLE tracks (
    id TEXT PRIMARY KEY NOT NULL,
    codec TEXT,
    sample_rate INTEGER,
    bit_depth INTEGER,
    channels INTEGER,
    bitrate_kbps INTEGER,
    duration_ms INTEGER,
    primary_location INTEGER REFERENCES locations(id) ON DELETE SET NULL
);

CREATE TABLE locations (
    id INTEGER PRIMARY KEY,
    track_id TEXT REFERENCES tracks(id) ON DELETE SET NULL,
    volume_id TEXT NOT NULL,
    root_path TEXT NOT NULL,
    relative_path TEXT NOT NULL,
    size INTEGER NOT NULL,
    mtime INTEGER NOT NULL,
    available INTEGER NOT NULL DEFAULT 1,
    title TEXT,
    artist TEXT,
    album_id TEXT REFERENCES albums(id),
    album_title TEXT,
    album_artist TEXT,
    compilation INTEGER NOT NULL DEFAULT 0,
    track_number INTEGER,
    track_total INTEGER,
    disc_number INTEGER,
    disc_total INTEGER,
    year INTEGER,
    genre TEXT,
    replay_gain_track_db REAL,
    replay_gain_track_peak REAL,
    replay_gain_album_db REAL,
    replay_gain_album_peak REAL,
    explicit INTEGER,
    has_lyrics INTEGER NOT NULL DEFAULT 0,
    art_id TEXT REFERENCES art(id),
    art_origin TEXT,
    UNIQUE (volume_id, root_path, relative_path)
);

-- The location key is copied from `locations` (a location's key is its row
-- identity and never changes) so the display-name pick is index-ordered.
CREATE TABLE location_artists (
    location_id INTEGER NOT NULL REFERENCES locations(id) ON DELETE CASCADE,
    artist_id TEXT NOT NULL REFERENCES artists(id) ON DELETE CASCADE,
    role TEXT NOT NULL,
    position INTEGER NOT NULL,
    name TEXT NOT NULL,
    volume_id TEXT NOT NULL,
    root_path TEXT NOT NULL,
    relative_path TEXT NOT NULL,
    PRIMARY KEY (location_id, artist_id, role)
);

CREATE TABLE analysis (
    track_id TEXT PRIMARY KEY NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    features TEXT NOT NULL
);

CREATE INDEX locations_track ON locations(track_id, volume_id, root_path, relative_path);
CREATE INDEX locations_album ON locations(album_id, volume_id, root_path, relative_path);
CREATE INDEX locations_root ON locations(volume_id, root_path);
CREATE INDEX location_artists_order ON location_artists(
    artist_id, volume_id, root_path, relative_path, role, position
);

CREATE VIRTUAL TABLE locations_fts USING fts5(
    title,
    artists,
    album,
    tokenize = 'unicode61 remove_diacritics 2'
);
"#;

/// The cover lookup finds an image's copies by its hash (`read::ART_SOURCES`). Without
/// this index every such lookup scans `locations`, and a first view of an album grid
/// makes hundreds of them on the one reader thread. It is partial: only locations
/// that carry an image are indexed.
const V2: &str = r#"
CREATE INDEX locations_art ON locations(art_id) WHERE art_id IS NOT NULL;
"#;
