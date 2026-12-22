//! Tag health (V2-D40): what is wrong with the tags of the library, found in one
//! read-only pass over the index, and the one-click fixes where the answer is clear.
//!
//! Nothing here writes a file or the index. A fix is **data**: the `[{ref, change}]`
//! that the tag editor's write job takes (`tag_write`, the app's `local_tags_write`),
//! so the user sees the exact change first and the write goes through the same path
//! and report as any edit.
//!
//! # What is checked
//!
//! One row per track: its **primary** location, which is the copy the editor writes
//! (a track kept in two files edits only its first, V2-D6). Albums are the index's
//! albums (`album_id`); files with no album title are grouped by their folder. Every
//! file in a group counts, whether or not its drive is connected.
//!
//! | Kind | Where | Found when |
//! |---|---|---|
//! | `missing_title`, `missing_artist` | album or folder | a file has no title / no artist |
//! | `missing_album` | folder | files with no album title |
//! | `missing_year` | album | no file has a year (some without one is `inconsistent_year`) |
//! | `missing_cover` | album | a file has no cover, or only a folder image (no embedded cover) |
//! | `missing_track_number` | album | a file has no track number |
//! | `duplicate_track_number` | album | two files of one disc share a number |
//! | `missing_album_artist` | album | no album artist, more than one track artist |
//! | `inconsistent_album_artist` | files of one folder with one album title | the album artist differs (or is missing on some); see below |
//! | `inconsistent_year`, `_genre`, `_disc_total`, `_track_total` | album | the values differ |
//! | `near_duplicate_album_title` | one album artist (or folder) | titles differ only in spelling (`names`: case, spaces, punctuation, accents, a leading "The") |
//! | `near_duplicate_album_artist`, `near_duplicate_artist` | library | names differ only in spelling; one row when it is the same files' artist and album artist |
//! | `near_duplicate_genre` | library | genres differ only in spelling |
//! | `several_genres` | library, one issue | a value lists several genres (`genres`); each value carries its parts |
//! | `not_reliable` | album or folder | the audio key is a `meta:` key (V2-D32) |
//! | `maybe_compilation` | album | the title reads like a compilation's and the files are not marked as one (`compilations`); a hint |
//!
//! A hint ([`IssueKind::is_hint`]) may be right as it is: it is listed apart and never
//! counted. It is ignored like any issue.
//!
//! # Flat folders
//!
//! A folder that holds several albums says nothing about which files belong together: two
//! bands' "Greatest Hits" in it are two albums (`split`). So in such a folder files of one
//! title count as one album only when they name the same artist and no two of them have
//! one track number, an album artist is only ever written to files by that artist, and an
//! album with no album artist that is really several gets no fix but that one.
//!
//! # One pass
//!
//! [`check`] opens its own read-only connection, so the library views' reader is
//! never held, reads every row in one transaction (a scan may be writing) with two bulk
//! queries and groups in memory. Blocking: call it from a plain thread, never an async
//! runtime thread (V2-D23).

mod analyze;
mod compilations;
mod genres;
mod load;
mod names;
mod numbers;
mod split;

#[cfg(test)]
mod tests;

/// Every genre a value lists, or itself when it is one genre.
pub use genres::every as every_genre;
/// The genres a value lists, as *Tidy genres* would start with them; the value itself when
/// it is one genre. The mixes read a list this way, so "Pop, Rock, Metal" is in Metal.
pub use genres::listed as listed_genres;
/// A name without its spelling: case, accents, punctuation, a leading "The" (`names`).
pub use names::loose as loose_name;

use oxitide_core::{AlbumRef, ArtRef, TrackRef};
use serde::Serialize;

use crate::audio_key::LOCAL_SOURCE_KEY;
use crate::index::{Error, Index};

/// What the pass depends on besides the index.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    /// V2-D30's setting. With it on, an index row whose art came from the folder says
    /// nothing about the embedded cover (the folder image wins over a cover that may be
    /// there), so such a file is not reported as missing its cover.
    pub prefer_folder_art: bool,
}

/// The result of one pass.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Report {
    /// Every issue found, ignored or not: the caller applies the ignores. Ordered by
    /// kind, then label, then subject.
    pub issues: Vec<Issue>,
    /// The tracks the pass looked at (one per track).
    pub tracks: u32,
}

/// The stable identifier of an issue's kind. The UI words each one itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueKind {
    MissingTitle,
    MissingArtist,
    MissingAlbum,
    MissingYear,
    MissingCover,
    MissingTrackNumber,
    DuplicateTrackNumber,
    MissingAlbumArtist,
    InconsistentAlbumArtist,
    InconsistentYear,
    InconsistentGenre,
    InconsistentDiscTotal,
    InconsistentTrackTotal,
    NearDuplicateAlbumTitle,
    NearDuplicateAlbumArtist,
    NearDuplicateArtist,
    NearDuplicateGenre,
    SeveralGenres,
    NotReliable,
    MaybeCompilation,
}

impl IssueKind {
    /// Every kind, in the order issues are listed.
    pub const ALL: [IssueKind; 20] = [
        IssueKind::MissingTitle,
        IssueKind::MissingArtist,
        IssueKind::MissingAlbum,
        IssueKind::MissingYear,
        IssueKind::MissingCover,
        IssueKind::MissingTrackNumber,
        IssueKind::DuplicateTrackNumber,
        IssueKind::MissingAlbumArtist,
        IssueKind::InconsistentAlbumArtist,
        IssueKind::InconsistentYear,
        IssueKind::InconsistentGenre,
        IssueKind::InconsistentDiscTotal,
        IssueKind::InconsistentTrackTotal,
        IssueKind::NearDuplicateAlbumTitle,
        IssueKind::NearDuplicateAlbumArtist,
        IssueKind::NearDuplicateArtist,
        IssueKind::NearDuplicateGenre,
        IssueKind::SeveralGenres,
        IssueKind::NotReliable,
        IssueKind::MaybeCompilation,
    ];

    /// Whether it is only a hint: listed apart and never counted.
    pub fn is_hint(self) -> bool {
        matches!(self, IssueKind::MaybeCompilation | IssueKind::SeveralGenres)
    }

    /// The identifier as it is serialized and stored in the ignores.
    pub fn as_str(self) -> &'static str {
        match self {
            IssueKind::MissingTitle => "missing_title",
            IssueKind::MissingArtist => "missing_artist",
            IssueKind::MissingAlbum => "missing_album",
            IssueKind::MissingYear => "missing_year",
            IssueKind::MissingCover => "missing_cover",
            IssueKind::MissingTrackNumber => "missing_track_number",
            IssueKind::DuplicateTrackNumber => "duplicate_track_number",
            IssueKind::MissingAlbumArtist => "missing_album_artist",
            IssueKind::InconsistentAlbumArtist => "inconsistent_album_artist",
            IssueKind::InconsistentYear => "inconsistent_year",
            IssueKind::InconsistentGenre => "inconsistent_genre",
            IssueKind::InconsistentDiscTotal => "inconsistent_disc_total",
            IssueKind::InconsistentTrackTotal => "inconsistent_track_total",
            IssueKind::NearDuplicateAlbumTitle => "near_duplicate_album_title",
            IssueKind::NearDuplicateAlbumArtist => "near_duplicate_album_artist",
            IssueKind::NearDuplicateArtist => "near_duplicate_artist",
            IssueKind::NearDuplicateGenre => "near_duplicate_genre",
            IssueKind::SeveralGenres => "several_genres",
            IssueKind::NotReliable => "not_reliable",
            IssueKind::MaybeCompilation => "maybe_compilation",
        }
    }
}

/// One thing wrong with the tags of some files.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Issue {
    pub kind: IssueKind,
    /// What the issue is about, stable while the problem stands, so an ignore keeps
    /// matching: the album's ref, `folder:<id>` for files with no album, `albumdir:<id>`
    /// for the files of one folder that share an album title, or for a library-wide
    /// group its normalised name. With `kind` it is the identity of an issue (and of its
    /// ignore). **A subject can hold a tag value: never log it.**
    pub subject: String,
    /// The album, when the issue is about one album.
    pub album: Option<AlbumRef>,
    /// What the row calls its subject: the album's title as most of its files spell it,
    /// the folder's path, or the commonest spelling of a name. Empty for `several_genres`,
    /// which is about no one thing.
    pub label: String,
    /// Who the album is by, for an issue about one album.
    pub artist: Option<String>,
    /// Covers for the row, the one on most of the files first; at most [`ROW_COVERS`].
    pub art: Vec<ArtRef>,
    /// The files the issue is about, in album order (disc, track, path).
    pub files: Vec<TrackRef>,
    /// For an inconsistency, a near-duplicate or `several_genres`: each value with its
    /// files, the most common first. Empty for the other kinds.
    pub values: Vec<ValueCount>,
    /// The one-click fix, when the answer is clear.
    pub fix: Option<Fix>,
}

/// One value of a field and the files that carry it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ValueCount {
    /// The value as the files spell it (a genre list joined with `"; "`); `None` when
    /// the field is missing.
    pub value: Option<String>,
    pub count: u32,
    pub files: Vec<TrackRef>,
    /// `several_genres` only: the genres the value lists.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<GenrePart>,
}

/// One genre of a value that lists several.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GenrePart {
    pub name: String,
    /// Picked to begin with.
    pub keep: bool,
}

/// Which one-click fix a [`Fix`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FixKind {
    /// Write the commonest value of the album to the files that differ.
    MostCommonValue,
    /// Set the album artist of an album to the one artist on more than half its tracks.
    SetAlbumArtist,
    /// Number the tracks of a disc in order.
    NumberInOrder,
    /// Write the commonest spelling of a name to the files that spell it otherwise.
    MostCommonSpelling,
    /// Embed the image in the files' folder as their front cover.
    UseFolderImage,
    /// Mark the album's files as a compilation's.
    MarkCompilation,
}

/// A one-click fix: the exact change, per file, that `local_tags_write` takes. Only
/// the files that change are listed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Fix {
    pub kind: FixKind,
    /// The value the fix writes, when it is one (the album artist, the spelling, the
    /// year). `None` for numbering and for a cover.
    pub value: Option<String>,
    pub edits: Vec<FixEdit>,
    /// Files the issue covers that the fix leaves out because their audio key is a
    /// `meta:` key (V2-D32), which the editor refuses.
    pub skipped_meta: u32,
}

/// One file of a fix: send the list as the edits of a job unchanged.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FixEdit {
    #[serde(rename = "ref")]
    pub track: TrackRef,
    pub change: FixChange,
}

/// The change to one file, in the wire shape of the editor's `TagChange` (camelCase;
/// a field left out is untouched). Fixes only ever set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FixChange {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artists: Option<Set<Vec<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album: Option<Set<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album_artist: Option<Set<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_number: Option<Set<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_total: Option<Set<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disc_total: Option<Set<u32>>,
    /// `2019`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub year: Option<Set<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub genres: Option<Set<Vec<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compilation: Option<Set<bool>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub front_cover: Option<Set<CoverFrom>>,
}

/// `{set: value}`: a field replaced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Set<T> {
    Set(T),
}

/// Where a new front cover comes from: the image in the file's own folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "source", rename_all = "camelCase")]
pub enum CoverFrom {
    Folder,
}

/// How many covers a row shows.
pub const ROW_COVERS: usize = 3;

/// Where a file's cover comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverNow {
    None,
    Embedded,
    Folder,
}

/// What the index knows of one file's tags: what a fix would replace. The primary copy, as
/// in the pass.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FileTags {
    #[serde(rename = "ref")]
    pub track: TrackRef,
    /// Whether the editor writes this file at all (V2-D32): not when its identity is its tags.
    pub editable: bool,
    pub file_name: String,
    pub title: Option<String>,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub album_ref: Option<AlbumRef>,
    pub album_artist: Option<String>,
    pub track_number: Option<u32>,
    pub track_total: Option<u32>,
    pub disc_number: Option<u32>,
    pub disc_total: Option<u32>,
    pub year: Option<u32>,
    pub genres: Vec<String>,
    pub compilation: bool,
    pub art: Option<ArtRef>,
    pub cover: CoverNow,
}

/// The tags of `tracks` as the index has them, in that order, so a dialog can show what a fix
/// replaces without opening a file. A track that is not there is left out. Blocking.
pub fn tags_of(index: &Index, tracks: &[TrackRef]) -> Result<Vec<FileTags>, Error> {
    let mut connection = crate::index::open_reader(index.path())?;
    let ids = tracks
        .iter()
        .filter(|track| track.source() == LOCAL_SOURCE_KEY)
        .map(|track| track.id());
    let files = load::read_some(&mut connection, ids)?;
    Ok(files.iter().map(load::File::now).collect())
}

/// Runs the checks over the whole index. Blocking; see the module doc.
pub fn check(index: &Index, options: Options) -> Result<Report, Error> {
    let mut connection = crate::index::open_reader(index.path())?;
    let files = load::read(&mut connection)?;
    let tracks = u32::try_from(files.len()).unwrap_or(u32::MAX);
    let issues = analyze::analyze(files, options);
    Ok(Report { issues, tracks })
}
