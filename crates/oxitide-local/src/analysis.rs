//! Stored track analyses (V2-D14, V2-D28, M6 T43): what the app's analysis job reads to
//! choose its next track, the counts its progress line shows, the rows the engine's measure
//! cache loads, and the two writes that record a result or a failure.
//!
//! This crate does not know the analysis itself (it never depends on `oxitide-audio`): a
//! result is the JSON the app hands over with its version, kept in `analysis`; a track
//! that could not be analysed is a row in `analysis_failures` (schema version 4) with a
//! short reason code and the size and modification time of the file that failed, so it is
//! tried again only when that file changes or the version moves on.
//!
//! # Threads
//!
//! Every read opens its **own** read-only connection (as tag health and the mixes do), so
//! neither the library views' reader nor the engine's track lookup is ever held, and
//! nothing keeps `local.db` open between calls (removing Local deletes the file). Writes go
//! through the index's writer thread, one short transaction each. All of it is blocking:
//! call it from a plain thread, never an async runtime thread (V2-D23).
//!
//! Nothing here logs a tag value or a path.

use std::path::PathBuf;

use rusqlite::{named_params, params_from_iter, types::Value, TransactionBehavior};

use crate::catalog::relative_path;
use crate::index::{open_reader, Error, Index};
use crate::volume::{LibraryRoot, VolumeId, VolumeLookup};

/// One track that needs analysing, with the file to decode: its primary location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// The audio key id (the part of the ref after `local:`).
    pub track: String,
    pub root: LibraryRoot,
    /// Forward-slash separated, relative to the root.
    pub relative_path: String,
    /// The file's size and modification time as the index has them; a failure records
    /// them, so the file is retried once it changes.
    pub size: u64,
    pub mtime: i64,
}

impl Candidate {
    /// The file's absolute path on the volume as it is mounted now, or `None` when the
    /// volume is not mounted (or the OS query failed) or the stored path is not a plain
    /// one. Asks the OS: call it on the job's thread.
    pub fn path(&self, lookup: &dyn VolumeLookup) -> Option<PathBuf> {
        let relative = relative_path(&self.relative_path)?;
        Some(self.root.resolve(lookup)?.join(relative))
    }
}

/// What the next pick asks for.
#[derive(Debug, Clone, Copy)]
pub struct Pick<'a> {
    /// The analysis version this build writes: a row of another version needs analysing.
    pub version: u32,
    /// Track ids to consider first, in this order (the upcoming queue's local tracks).
    pub first: &'a [String],
    /// Volumes whose files are left for later (the playing file's drive, a drive that is
    /// away).
    pub skip_volumes: &'a [VolumeId],
    /// Tracks left for later (a file that could not be read this time but is not known to
    /// be bad: it vanished, or the OS refused it for a moment).
    pub skip_tracks: &'a [String],
    /// At most this many candidates.
    pub limit: usize,
}

/// Why a track could not be analysed. Stored as its code, never as a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureReason {
    /// Under the analysis's minimum length.
    TooShort,
    /// The decoder reported a format the analysis cannot take.
    BadFormat,
    /// The file could not be opened or decoded.
    File,
}

impl FailureReason {
    pub fn as_str(self) -> &'static str {
        match self {
            FailureReason::TooShort => "too_short",
            FailureReason::BadFormat => "bad_format",
            FailureReason::File => "file",
        }
    }
}

/// A failure to record: which track, at which analysis version, why, and the file it
/// failed on (its size and modification time as the candidate had them).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub track: String,
    pub version: u32,
    pub reason: FailureReason,
    pub size: u64,
    pub mtime: i64,
}

/// The progress line's numbers at one analysis version.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AnalysisCounts {
    /// Tracks in the index.
    pub total: u64,
    /// Tracks with an analysis of this version.
    pub analysed: u64,
    /// Tracks without one whose last try at this version failed.
    pub failed: u64,
}

/// One stored analysis of the asked version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRow {
    pub track: String,
    /// The JSON the app stored.
    pub features: String,
}

/// Every track with its primary location, its analysis and its failure.
const TRACKS: &str = "FROM tracks t
     JOIN locations l ON l.id = t.primary_location
     LEFT JOIN analysis a ON a.track_id = t.id
     LEFT JOIN analysis_failures f ON f.track_id = t.id
     LEFT JOIN track_added ta ON ta.track_id = t.id";

/// A track is due: no analysis of version `?1`, and no failure of version `?1` on the
/// same file. Every statement built on it binds the version first; its later plain `?`s
/// number from 2.
const DUE: &str = "(a.track_id IS NULL OR a.version <> ?1)
       AND (f.track_id IS NULL OR f.version <> ?1
            OR f.size <> l.size OR f.mtime <> l.mtime)";

const COLUMNS: &str = "SELECT t.id, l.volume_id, l.root_path, l.relative_path, l.size, l.mtime ";

/// The next tracks to analyse: first the asked ids that need it, in their order, then the
/// rest, the most recently added first (T44's added time, else the file's modification
/// time), then by track id. Tracks on a skipped volume are left out. Blocking; see the
/// module doc.
pub fn candidates(index: &Index, pick: &Pick<'_>) -> Result<Vec<Candidate>, Error> {
    let mut out: Vec<Candidate> = Vec::new();
    if pick.limit == 0 {
        return Ok(out);
    }
    let mut connection = open_reader(index.path())?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Deferred)?;
    let skip = skip_clause(pick.skip_volumes.len(), pick.skip_tracks.len());
    // What can be analysed now: due, and the file is available.
    let needs = format!("{TRACKS} WHERE l.available = 1 AND {DUE}");
    {
        let sql = format!("{COLUMNS}{needs} AND t.id = ? {skip}");
        let mut statement = transaction.prepare(&sql)?;
        for id in pick.first {
            if out.len() >= pick.limit {
                break;
            }
            if out.iter().any(|candidate| &candidate.track == id) {
                continue;
            }
            let mut values = vec![version_value(pick.version)];
            values.push(Value::Text(id.clone()));
            values.extend(skip_values(pick));
            let mut rows = statement.query(params_from_iter(values))?;
            if let Some(row) = rows.next()? {
                out.push(candidate_of(row)?);
            }
        }
    }
    if out.len() < pick.limit {
        let sql = format!(
            "{COLUMNS}{needs} {skip}
             ORDER BY COALESCE(ta.added_at, l.added_at, l.mtime / 1000000000) DESC, t.id
             LIMIT ?"
        );
        let mut statement = transaction.prepare(&sql)?;
        let mut values = vec![version_value(pick.version)];
        values.extend(skip_values(pick));
        // Room for the ids already picked, which the bulk read finds again.
        let limit = pick.limit.saturating_add(out.len());
        values.push(Value::Integer(i64::try_from(limit).unwrap_or(i64::MAX)));
        let mut rows = statement.query(params_from_iter(values))?;
        while let Some(row) = rows.next()? {
            if out.len() >= pick.limit {
                break;
            }
            let candidate = candidate_of(row)?;
            if !out.iter().any(|known| known.track == candidate.track) {
                out.push(candidate);
            }
        }
    }
    transaction.finish()?;
    Ok(out)
}

/// The tracks due at `version`, counted per volume of their primary location, whether or
/// not the index has that location available (the scan host marks a drive that left
/// unavailable). The caller knows which of the volumes are away. Blocking; see the module
/// doc.
pub fn due_by_volume(index: &Index, version: u32) -> Result<Vec<(VolumeId, u64)>, Error> {
    let connection = open_reader(index.path())?;
    let sql = format!("SELECT l.volume_id, count(*) {TRACKS} WHERE {DUE} GROUP BY l.volume_id");
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map([version_value(version)], |row| {
        let count: i64 = row.get(1)?;
        Ok((
            VolumeId::from_stored(row.get::<_, String>(0)?),
            u64::try_from(count).unwrap_or(0),
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// The tracks the job cannot reach although their drive is there (M6 T51): neither analysed
/// nor failed at `version`, and their primary location is marked unavailable on a volume
/// that is not in `away` (the file vanished: playback or the job found it gone, or the scan
/// could not list its folder), or they have no primary location at all. The job only
/// analyses the primary location's file, and only while it is available, so these wait
/// until a rescan finds the file again (or removes it, which takes a track with no other
/// copy out of the index) or *Forget missing* removes them. A track on a drive in `away` is
/// the away count's, never this one's. Disjoint from [`AnalysisCounts`]' `analysed` and
/// `failed`. One count on its own read-only connection. Blocking; see the module doc.
pub fn missing(index: &Index, version: u32, away: &[VolumeId]) -> Result<u64, Error> {
    let connection = open_reader(index.path())?;
    let away_clause = if away.is_empty() {
        String::new()
    } else {
        format!(
            "AND l.volume_id NOT IN ({})",
            vec!["?"; away.len()].join(", ")
        )
    };
    let sql = format!(
        "SELECT count(*) FROM tracks t
         LEFT JOIN locations l ON l.id = t.primary_location
         WHERE NOT EXISTS (SELECT 1 FROM analysis a
                           WHERE a.track_id = t.id AND a.version = ?1)
           AND NOT EXISTS (SELECT 1 FROM analysis_failures f
                           WHERE f.track_id = t.id AND f.version = ?1)
           AND (l.id IS NULL OR (l.available = 0 {away_clause}))"
    );
    let mut values = vec![version_value(version)];
    values.extend(
        away.iter()
            .map(|volume| Value::Text(volume.as_str().to_owned())),
    );
    let count: i64 = connection.query_row(&sql, params_from_iter(values), |row| row.get(0))?;
    Ok(u64::try_from(count).unwrap_or(0))
}

/// The value bound to [`DUE`]'s `?1`.
fn version_value(version: u32) -> Value {
    Value::Integer(i64::from(version))
}

/// The skipped volumes, then the skipped tracks, in [`skip_clause`]'s order.
fn skip_values<'a>(pick: &'a Pick<'_>) -> impl Iterator<Item = Value> + 'a {
    pick.skip_volumes
        .iter()
        .map(|volume| Value::Text(volume.as_str().to_owned()))
        .chain(pick.skip_tracks.iter().map(|id| Value::Text(id.clone())))
}

fn skip_clause(volumes: usize, tracks: usize) -> String {
    let mut clause = String::new();
    if volumes > 0 {
        clause.push_str(&format!(
            "AND l.volume_id NOT IN ({}) ",
            vec!["?"; volumes].join(", ")
        ));
    }
    if tracks > 0 {
        clause.push_str(&format!(
            "AND t.id NOT IN ({}) ",
            vec!["?"; tracks].join(", ")
        ));
    }
    clause
}

fn candidate_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<Candidate> {
    let size: i64 = row.get(4)?;
    Ok(Candidate {
        track: row.get(0)?,
        root: LibraryRoot {
            volume: VolumeId::from_stored(row.get::<_, String>(1)?),
            path_in_volume: row.get(2)?,
            label: None,
        },
        relative_path: row.get(3)?,
        size: u64::try_from(size).unwrap_or(0),
        mtime: row.get(5)?,
    })
}

/// The progress line's counts at `version`. Blocking; see the module doc.
pub fn counts(index: &Index, version: u32) -> Result<AnalysisCounts, Error> {
    let mut connection = open_reader(index.path())?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Deferred)?;
    let total: i64 = transaction.query_row("SELECT count(*) FROM tracks", [], |row| row.get(0))?;
    let count = |sql: &str| -> rusqlite::Result<u64> {
        let value: i64 =
            transaction.query_row(sql, named_params! { ":version": version }, |row| row.get(0))?;
        Ok(u64::try_from(value).unwrap_or(0))
    };
    let counts = AnalysisCounts {
        total: u64::try_from(total).unwrap_or(0),
        analysed: count(
            "SELECT count(*) FROM analysis a JOIN tracks t ON t.id = a.track_id
             WHERE a.version = :version",
        )?,
        failed: count(
            "SELECT count(*) FROM analysis_failures f JOIN tracks t ON t.id = f.track_id
             WHERE f.version = :version
               AND NOT EXISTS (SELECT 1 FROM analysis a
                               WHERE a.track_id = f.track_id AND a.version = :version)",
        )?,
    };
    transaction.finish()?;
    Ok(counts)
}

/// The stored analyses of `ids` whose version is `version`, in no particular order; an id
/// with none (or of another version) is simply missing. Blocking; see the module doc.
pub fn stored(index: &Index, version: u32, ids: &[String]) -> Result<Vec<StoredRow>, Error> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let connection = open_reader(index.path())?;
    let sql = format!(
        "SELECT track_id, features FROM analysis WHERE version = ? AND track_id IN ({})",
        vec!["?"; ids.len()].join(", ")
    );
    let mut values = vec![Value::Integer(i64::from(version))];
    values.extend(ids.iter().map(|id| Value::Text(id.clone())));
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(values), |row| {
        Ok(StoredRow {
            track: row.get(0)?,
            features: row.get(1)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Hands every stored analysis of `version` whose track is in the index to `visit` (the
/// track id, then the JSON), ordered by track id, one row at a time, and returns how many
/// it visited. The mixes read the whole library this way: [`stored`] binds one variable
/// per id and returns every row's JSON at once, which a library of tens of thousands of
/// tracks would turn into tens of MB held together. Here each row's text is borrowed for
/// the call only. Blocking; see the module doc.
pub fn for_each_stored(
    index: &Index,
    version: u32,
    mut visit: impl FnMut(&str, &str),
) -> Result<u64, Error> {
    let mut connection = open_reader(index.path())?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Deferred)?;
    let mut visited: u64 = 0;
    {
        let mut statement = transaction.prepare(
            "SELECT a.track_id, a.features FROM analysis a JOIN tracks t ON t.id = a.track_id
             WHERE a.version = :version
             ORDER BY a.track_id",
        )?;
        let mut rows = statement.query(named_params! { ":version": version })?;
        while let Some(row) = rows.next()? {
            let track = text(row, 0)?;
            let features = text(row, 1)?;
            visit(track, features);
            visited += 1;
        }
    }
    transaction.finish()?;
    Ok(visited)
}

/// A text column borrowed from the row, without copying it.
fn text<'a>(row: &'a rusqlite::Row<'_>, column: usize) -> rusqlite::Result<&'a str> {
    row.get_ref(column)?.as_str().map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

/// The volume of a track's primary location, `None` for a track the index does not know.
/// Blocking; see the module doc.
pub fn primary_volume(index: &Index, track: &str) -> Result<Option<VolumeId>, Error> {
    let connection = open_reader(index.path())?;
    let mut statement = connection.prepare(
        "SELECT l.volume_id FROM tracks t JOIN locations l ON l.id = t.primary_location
         WHERE t.id = :id",
    )?;
    let mut rows = statement.query(named_params! { ":id": track })?;
    match rows.next()? {
        Some(row) => Ok(Some(VolumeId::from_stored(row.get::<_, String>(0)?))),
        None => Ok(None),
    }
}

impl Index {
    /// Stores one track's analysis (`features`, the app's JSON) at `version`, replacing
    /// any earlier one and clearing a recorded failure. Returns `false`, and writes
    /// nothing, when the track is no longer in the index (a scan removed it while it was
    /// analysed). One transaction on the writer thread.
    pub fn store_analysis(
        &self,
        track: &str,
        version: u32,
        features: String,
    ) -> Result<bool, Error> {
        let track = track.to_owned();
        self.writer()
            .submit(move |connection| {
                let transaction = connection.transaction()?;
                let stored = transaction.execute(
                    "INSERT INTO analysis (track_id, version, features)
                     SELECT :id, :version, :features
                     WHERE EXISTS (SELECT 1 FROM tracks WHERE id = :id)
                     ON CONFLICT (track_id) DO UPDATE
                         SET version = excluded.version, features = excluded.features",
                    named_params! {
                        ":id": track,
                        ":version": version,
                        ":features": features,
                    },
                )?;
                transaction.execute(
                    "DELETE FROM analysis_failures WHERE track_id = :id",
                    named_params! { ":id": track },
                )?;
                transaction.commit()?;
                Ok(stored > 0)
            })
            .map_err(Error::from)
    }

    /// Records that a track could not be analysed (see [`Failure`]), replacing an earlier
    /// failure. An analysis of another version stays: it is still the newest the track has.
    /// Returns `false`, and writes nothing, when the track is no longer in the index. One
    /// transaction on the writer thread.
    pub fn record_analysis_failure(&self, failure: Failure) -> Result<bool, Error> {
        self.writer()
            .submit(move |connection| {
                let transaction = connection.transaction()?;
                let size = i64::try_from(failure.size).unwrap_or(i64::MAX);
                let stored = transaction.execute(
                    "INSERT INTO analysis_failures (track_id, version, reason, size, mtime)
                     SELECT :id, :version, :reason, :size, :mtime
                     WHERE EXISTS (SELECT 1 FROM tracks WHERE id = :id)
                     ON CONFLICT (track_id) DO UPDATE
                         SET version = excluded.version, reason = excluded.reason,
                             size = excluded.size, mtime = excluded.mtime",
                    named_params! {
                        ":id": failure.track,
                        ":version": failure.version,
                        ":reason": failure.reason.as_str(),
                        ":size": size,
                        ":mtime": failure.mtime,
                    },
                )?;
                transaction.commit()?;
                Ok(stored > 0)
            })
            .map_err(Error::from)
    }
}

#[cfg(test)]
mod tests;
