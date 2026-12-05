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
    Migration {
        version: 3,
        sql: V3,
    },
    Migration {
        version: 4,
        sql: V4,
    },
    Migration {
        version: 5,
        sql: V5,
    },
    Migration {
        version: 6,
        sql: V6,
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

/// When a file was added to the library (V2-D15, M6 T44), in Unix **seconds**.
///
/// `locations.added_at` is the file's creation time (its modification time where the
/// filesystem has none), set once by the scanner when it first indexes the location and
/// never changed by a rescan or a tag write. A row from before this version is `NULL`
/// until the next scan fills it.
///
/// `track_added` keeps the **earliest** time seen for an audio key and is not tied to
/// `tracks` (no foreign key): a file that moves is found again by its key, and by then the
/// scan has already removed the old location and, with it, the track row. Only "forget
/// missing" and "forget folder" clean it (`write::forget_*`).
const V3: &str = r#"
ALTER TABLE locations ADD COLUMN added_at INTEGER;

CREATE TABLE track_added (
    track_id TEXT PRIMARY KEY NOT NULL,
    added_at INTEGER NOT NULL
);
"#;

/// Tracks the analysis job could not analyse (V2-D28, M6 T43), so a pass does not retry
/// them on every start. `analysis.features` is `NOT NULL`, so a failure is a row of its
/// own rather than an empty analysis.
///
/// `version` is the analysis version that failed (a version bump retries every failure);
/// `reason` is a short code (`too_short`, `bad_format`, `file`), never a message, since a
/// file error names a path; `size` and `mtime` are the primary location's at the failure,
/// so a changed file is tried again. A track that goes takes its row with it (the cascade,
/// and `prune_track` deletes it explicitly like `analysis`).
const V4: &str = r#"
CREATE TABLE analysis_failures (
    track_id TEXT PRIMARY KEY NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    reason TEXT NOT NULL,
    size INTEGER NOT NULL,
    mtime INTEGER NOT NULL
);
"#;

/// The rules each root was last fully scanned under, so a change of rule reaches files
/// whose size and modification time did not change:
///
/// - `prefer_folder`: whether a folder image came before the embedded cover (V2-D30). A
///   scan under the other setting chooses the art of every unchanged file again,
///   reading only its cover.
/// - `tag_reader`: the version of what the tag reader makes of a file
///   (`tags::READER_VERSION`). A scan under a newer reader reads every unchanged file's
///   tags again; the files keep their tracks.
///
/// A root with no row (every root of an index from before this version) gets both once.
const V5: &str = r#"
CREATE TABLE root_scan (
    volume_id TEXT NOT NULL,
    root_path TEXT NOT NULL,
    prefer_folder INTEGER NOT NULL,
    tag_reader INTEGER NOT NULL,
    PRIMARY KEY (volume_id, root_path)
);
"#;

/// Pictures looked up on a service for what the files lack (V2-D44): an artist's
/// picture (`kind` `artist`, `subject` the artist id) or the cover of an album with no
/// image (`album`, the album id), one row per service asked.
///
/// - `art_source` / `art_id`: the picture found, as an art ref's two halves
///   (`tidal` and a TIDAL image uuid, or `local` and the hash of a downloaded image);
///   both NULL when the service had no match, so it is not asked again until
///   `checked_at` is old.
/// - `matched_by`: how the match was confirmed, for the log and the docs.
///
/// Subjects are the index's own ids, which are derived from tags (V2-D31), so a
/// rebuilt index finds its rows again only if this table survived; a lost row is
/// looked up again.
const V6: &str = r#"
CREATE TABLE fetched_art (
    kind TEXT NOT NULL CHECK (kind IN ('artist', 'album')),
    subject TEXT NOT NULL,
    service TEXT NOT NULL,
    art_source TEXT,
    art_id TEXT,
    matched_by TEXT,
    checked_at INTEGER NOT NULL,
    PRIMARY KEY (kind, subject, service),
    CHECK ((art_source IS NULL) = (art_id IS NULL))
);
"#;
