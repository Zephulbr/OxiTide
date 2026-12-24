//! The `library.db` schema (V2-D12, V2-D21, V2-D40).
//!
//! Every row here is something the user made and nothing rebuilds: a favorite,
//! a playlist, an ignored tag-health issue. Timestamps are Unix milliseconds
//! (UTC). A playlist id is a random UUID, so it is never reused, even by a
//! restored backup.

use oxitide_local::db::Migration;

/// The migrations this build knows, in order. A shipped migration is never
/// edited: the next change is a new entry.
pub(super) const MIGRATIONS: &[Migration] = &[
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
];

/// The schema version this build writes.
pub(super) fn supported_version() -> u32 {
    MIGRATIONS.last().map_or(0, |migration| migration.version)
}

pub(super) const V1: &str = r#"
-- Favorites the source cannot keep itself (V2-D12). `kind` is `track`, `album`
-- or `artist` and `ref` the item's source ref. An album or artist also keeps up
-- to five track refs in `anchors` (a JSON list), to find it again after a rename.
CREATE TABLE favorites (
    kind TEXT NOT NULL CHECK (kind IN ('track', 'album', 'artist')),
    ref TEXT NOT NULL,
    added_at INTEGER NOT NULL,
    anchors TEXT,
    PRIMARY KEY (kind, ref)
);

-- OxiTide playlists (V2-D21). `id` is `oxitide:<uuid>`; the UUID is random, so
-- an id is never handed out twice.
CREATE TABLE playlists (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

-- The entries of a playlist in order (V2-D21). `snapshot` is the `QueueItem`
-- shape as JSON, so a row still shows its title when its source is disabled.
-- Positions are unique within a playlist; a reorder rewrites them together.
CREATE TABLE playlist_entries (
    playlist_id TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    track_ref TEXT NOT NULL,
    snapshot TEXT NOT NULL,
    added_at INTEGER NOT NULL,
    PRIMARY KEY (playlist_id, position)
);

-- Tag-health issues the user chose to ignore for an album (V2-D40). Stored here,
-- not in `local.db`, so the choice is backed up with the rest.
CREATE TABLE tag_health_ignores (
    album_ref TEXT NOT NULL,
    issue TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (album_ref, issue)
);
"#;

/// Tag health (V2-D40, M5 T39). Version 1 created `tag_health_ignores` keyed by an album
/// and an issue name, written by nothing. An ignore is now keyed by the issue's `subject`
/// (an album ref, a folder or a library-wide group's name) and `kind` (the issue's stable
/// identifier), because most kinds are not about one album. The columns are renamed, so a
/// row that exists keeps its values; the primary key follows the rename.
pub(super) const V2: &str = r#"
ALTER TABLE tag_health_ignores RENAME COLUMN album_ref TO subject;
ALTER TABLE tag_health_ignores RENAME COLUMN issue TO kind;
"#;

/// Recently deleted (BK-D18). A deleted playlist keeps its row, its id and its entries,
/// with the time it was deleted (Unix milliseconds, UTC); a live one has none. One row per
/// id either way, so bringing a playlist back can never make a second copy of it.
pub(super) const V3: &str = r#"
ALTER TABLE playlists ADD COLUMN deleted_at INTEGER;
"#;
