//! The request of a tag write: which fields to set or clear (V2-D39), and the
//! up-front validation that keeps a bad request away from the user's files.

use std::fmt;
use std::str::FromStr;

use lofty::picture::{MimeType, Picture, PictureInformation, PictureType};
use lofty::tag::items::Timestamp;

use super::WriteError;
use crate::tags::normalize_name;

/// What to do with one field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit<T> {
    /// Replace the field with this value.
    Set(T),
    /// Remove the field.
    Clear,
}

/// A field the editor writes. The identifiers are stable: the UI maps them to
/// labels and to field-level messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TagField {
    Title,
    Artists,
    Album,
    AlbumArtist,
    TrackNumber,
    TrackTotal,
    DiscNumber,
    DiscTotal,
    Year,
    Genres,
    Composer,
    Compilation,
    Comment,
    FrontCover,
}

impl TagField {
    /// A stable lowercase identifier, for example `"album_artist"`.
    pub fn as_str(self) -> &'static str {
        match self {
            TagField::Title => "title",
            TagField::Artists => "artists",
            TagField::Album => "album",
            TagField::AlbumArtist => "album_artist",
            TagField::TrackNumber => "track_number",
            TagField::TrackTotal => "track_total",
            TagField::DiscNumber => "disc_number",
            TagField::DiscTotal => "disc_total",
            TagField::Year => "year",
            TagField::Genres => "genres",
            TagField::Composer => "composer",
            TagField::Compilation => "compilation",
            TagField::Comment => "comment",
            TagField::FrontCover => "front_cover",
        }
    }
}

impl fmt::Display for TagField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The image formats a cover may have (V2-D39).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoverMime {
    Jpeg,
    Png,
}

/// A front cover to embed. The bytes are written as they are: never resized,
/// never re-encoded.
#[derive(Clone, PartialEq, Eq)]
pub struct CoverImage {
    pub mime: CoverMime,
    pub data: Vec<u8>,
}

impl fmt::Debug for CoverImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CoverImage")
            .field("mime", &self.mime)
            .field("bytes", &self.data.len())
            .finish()
    }
}

/// The fields to write. A field that is `None` is left exactly as it is; one
/// that is `Some` is replaced or removed.
///
/// `year` is a 4-digit year (`"2019"`) or an ISO date (`"2019-05-01"`).
/// Multi-values (`artists`, `genres`) are lists of names that contain no `;`
/// (V2-D29 splits on it); the file stores them as repeated fields, as one
/// NUL-separated ID3v2.4 frame, or joined with `"; "` in an ID3v2.3 frame.
/// A track or disc total needs a number: clearing a number clears its total
/// too, and a total set alone is refused.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TagChange {
    pub title: Option<Edit<String>>,
    pub artists: Option<Edit<Vec<String>>>,
    pub album: Option<Edit<String>>,
    pub album_artist: Option<Edit<String>>,
    pub track_number: Option<Edit<u32>>,
    pub track_total: Option<Edit<u32>>,
    pub disc_number: Option<Edit<u32>>,
    pub disc_total: Option<Edit<u32>>,
    pub year: Option<Edit<String>>,
    pub genres: Option<Edit<Vec<String>>>,
    pub composer: Option<Edit<String>>,
    /// `Set(false)` and `Clear` both remove the flag.
    pub compilation: Option<Edit<bool>>,
    pub comment: Option<Edit<String>>,
    /// `Set` replaces the front cover and keeps other pictures; `Clear`
    /// removes every embedded picture, because the app shows the first picture
    /// when a file has no front cover.
    pub front_cover: Option<Edit<CoverImage>>,
}

impl TagChange {
    /// The fields this change touches, in a fixed order.
    pub fn fields(&self) -> Vec<TagField> {
        let touched = [
            (TagField::Title, self.title.is_some()),
            (TagField::Artists, self.artists.is_some()),
            (TagField::Album, self.album.is_some()),
            (TagField::AlbumArtist, self.album_artist.is_some()),
            (TagField::TrackNumber, self.track_number.is_some()),
            (TagField::TrackTotal, self.track_total.is_some()),
            (TagField::DiscNumber, self.disc_number.is_some()),
            (TagField::DiscTotal, self.disc_total.is_some()),
            (TagField::Year, self.year.is_some()),
            (TagField::Genres, self.genres.is_some()),
            (TagField::Composer, self.composer.is_some()),
            (TagField::Compilation, self.compilation.is_some()),
            (TagField::Comment, self.comment.is_some()),
            (TagField::FrontCover, self.front_cover.is_some()),
        ];
        touched
            .into_iter()
            .filter_map(|(field, set)| set.then_some(field))
            .collect()
    }

    /// Whether the change touches no field.
    pub fn is_empty(&self) -> bool {
        self.fields().is_empty()
    }
}

/// The longest title, name or genre, in characters.
const MAX_TEXT: usize = 1_000;
/// The longest comment, in characters.
const MAX_COMMENT: usize = 20_000;
/// The most names in one multi-value field.
const MAX_NAMES: usize = 64;
/// MP4 stores track and disc numbers in 16 bits.
const MAX_NUMBER: u32 = 65_535;
/// FLAC picture blocks hold at most 2^24 - 1 bytes.
const MAX_COVER_BYTES: usize = 15 * 1024 * 1024;

/// Why a request was refused. The UI maps these to messages; none carries a
/// value from the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InvalidReason {
    /// A value is empty after trimming, or a list has no values: clear the
    /// field instead.
    #[error("the value is empty")]
    Empty,
    #[error("the value is too long")]
    TooLong,
    #[error("the value contains a control character")]
    ControlCharacter,
    #[error("there are too many values")]
    TooManyValues,
    /// A name contains `;`, which separates several values.
    #[error("a value contains ';'")]
    Separator,
    #[error("the number must be between 1 and 65535")]
    NumberRange,
    #[error("the date must be a 4-digit year or a date like 2019-05-01")]
    DateFormat,
    /// A track or disc total with no number.
    #[error("a total needs a number")]
    TotalWithoutNumber,
    #[error("the number is above the total")]
    NumberAboveTotal,
    #[error("the image is empty")]
    CoverEmpty,
    #[error("the image is too large to embed")]
    CoverTooLarge,
    /// The bytes do not start like the declared JPEG or PNG.
    #[error("the bytes are not the declared image format")]
    CoverNotThatFormat,
    #[error("the image cannot be read")]
    CoverUnreadable,
}

/// A request that passed validation: texts trimmed, names de-duplicated, the
/// date parsed and the cover checked. Everything the format code writes comes
/// from here.
pub(super) struct Plan {
    pub title: Option<Edit<String>>,
    pub artists: Option<Edit<Vec<String>>>,
    pub album: Option<Edit<String>>,
    pub album_artist: Option<Edit<String>>,
    pub track_number: Option<Edit<u32>>,
    pub track_total: Option<Edit<u32>>,
    pub disc_number: Option<Edit<u32>>,
    pub disc_total: Option<Edit<u32>>,
    pub date: Option<Edit<Timestamp>>,
    pub genres: Option<Edit<Vec<String>>>,
    pub composer: Option<Edit<String>>,
    pub compilation: Option<Edit<bool>>,
    pub comment: Option<Edit<String>>,
    pub cover: Option<Edit<Cover>>,
}

/// A validated cover.
#[derive(Clone)]
pub(super) struct Cover {
    pub picture: Picture,
    pub data: Vec<u8>,
}

impl Plan {
    pub(super) fn touches_track(&self) -> bool {
        self.track_number.is_some() || self.track_total.is_some()
    }

    pub(super) fn touches_disc(&self) -> bool {
        self.disc_number.is_some() || self.disc_total.is_some()
    }
}

/// The edits of one number and its total (`3/12`).
pub(super) struct PositionFields<'a> {
    pub number: Option<&'a Edit<u32>>,
    pub total: Option<&'a Edit<u32>>,
    pub number_field: TagField,
    pub total_field: TagField,
}

impl<'a> PositionFields<'a> {
    pub(super) fn track(number: Option<&'a Edit<u32>>, total: Option<&'a Edit<u32>>) -> Self {
        Self {
            number,
            total,
            number_field: TagField::TrackNumber,
            total_field: TagField::TrackTotal,
        }
    }

    pub(super) fn disc(number: Option<&'a Edit<u32>>, total: Option<&'a Edit<u32>>) -> Self {
        Self {
            number,
            total,
            number_field: TagField::DiscNumber,
            total_field: TagField::DiscTotal,
        }
    }
}

/// The (number, total) a file ends up with: what it has now, changed by the
/// request. A total cannot stand without a number, so clearing the number
/// clears the total and setting a total alone on a file without a number is
/// refused; a number above its total is refused.
pub(super) fn merge_position(
    current: (Option<u32>, Option<u32>),
    fields: &PositionFields<'_>,
) -> Result<(Option<u32>, Option<u32>), WriteError> {
    let (mut number, mut total) = current;
    match fields.number {
        Some(Edit::Set(value)) => number = Some(*value),
        Some(Edit::Clear) => {
            number = None;
            if !matches!(fields.total, Some(Edit::Set(_))) {
                total = None;
            }
        }
        None => {}
    }
    match fields.total {
        Some(Edit::Set(value)) => total = Some(*value),
        Some(Edit::Clear) => total = None,
        None => {}
    }
    if number.is_none() && total.is_some() {
        return Err(invalid(
            fields.total_field,
            InvalidReason::TotalWithoutNumber,
        ));
    }
    if let (Some(number), Some(total)) = (number, total) {
        if number > total {
            return Err(invalid(
                fields.number_field,
                InvalidReason::NumberAboveTotal,
            ));
        }
    }
    Ok((number, total))
}

fn invalid(field: TagField, reason: InvalidReason) -> WriteError {
    WriteError::InvalidChange { field, reason }
}

/// Checks a request before any file is opened.
pub(super) fn validate(change: &TagChange) -> Result<Plan, WriteError> {
    if change.is_empty() {
        return Err(WriteError::NothingToWrite);
    }
    Ok(Plan {
        title: text(TagField::Title, &change.title, MAX_TEXT, false)?,
        artists: names(TagField::Artists, &change.artists)?,
        album: text(TagField::Album, &change.album, MAX_TEXT, false)?,
        album_artist: text(TagField::AlbumArtist, &change.album_artist, MAX_TEXT, false)?,
        track_number: number(TagField::TrackNumber, &change.track_number)?,
        track_total: number(TagField::TrackTotal, &change.track_total)?,
        disc_number: number(TagField::DiscNumber, &change.disc_number)?,
        disc_total: number(TagField::DiscTotal, &change.disc_total)?,
        date: date(&change.year)?,
        genres: names(TagField::Genres, &change.genres)?,
        composer: text(TagField::Composer, &change.composer, MAX_TEXT, false)?,
        compilation: change.compilation.clone(),
        comment: text(TagField::Comment, &change.comment, MAX_COMMENT, true)?,
        cover: cover(&change.front_cover)?,
    })
}

/// A trimmed, non-empty text without control characters (a comment may span
/// lines).
fn text(
    field: TagField,
    edit: &Option<Edit<String>>,
    max_chars: usize,
    multiline: bool,
) -> Result<Option<Edit<String>>, WriteError> {
    match edit {
        None => Ok(None),
        Some(Edit::Clear) => Ok(Some(Edit::Clear)),
        Some(Edit::Set(value)) => {
            let value = clean_text(field, value, max_chars, multiline)?;
            Ok(Some(Edit::Set(value)))
        }
    }
}

fn clean_text(
    field: TagField,
    value: &str,
    max_chars: usize,
    multiline: bool,
) -> Result<String, WriteError> {
    let value = value.trim();
    if value.is_empty() {
        return Err(invalid(field, InvalidReason::Empty));
    }
    if value.chars().count() > max_chars {
        return Err(invalid(field, InvalidReason::TooLong));
    }
    let allowed = |c: char| !c.is_control() || (multiline && matches!(c, '\n' | '\r' | '\t'));
    if !value.chars().all(allowed) {
        return Err(invalid(field, InvalidReason::ControlCharacter));
    }
    Ok(value.to_owned())
}

/// A multi-value field: trimmed names, none empty, none containing `;`, no two
/// the same after normalisation (the reader drops such a duplicate).
fn names(
    field: TagField,
    edit: &Option<Edit<Vec<String>>>,
) -> Result<Option<Edit<Vec<String>>>, WriteError> {
    let values = match edit {
        None => return Ok(None),
        Some(Edit::Clear) => return Ok(Some(Edit::Clear)),
        Some(Edit::Set(values)) => values,
    };
    if values.is_empty() {
        return Err(invalid(field, InvalidReason::Empty));
    }
    if values.len() > MAX_NAMES {
        return Err(invalid(field, InvalidReason::TooManyValues));
    }
    let mut seen = std::collections::HashSet::new();
    let mut kept = Vec::with_capacity(values.len());
    for value in values {
        let name = clean_text(field, value, MAX_TEXT, false)?;
        if name.contains(';') {
            return Err(invalid(field, InvalidReason::Separator));
        }
        if seen.insert(normalize_name(&name)) {
            kept.push(name);
        }
    }
    Ok(Some(Edit::Set(kept)))
}

fn number(field: TagField, edit: &Option<Edit<u32>>) -> Result<Option<Edit<u32>>, WriteError> {
    match edit {
        Some(Edit::Set(value)) if !(1..=MAX_NUMBER).contains(value) => {
            Err(invalid(field, InvalidReason::NumberRange))
        }
        other => Ok(other.clone()),
    }
}

/// A 4-digit year or a full ISO date.
fn date(edit: &Option<Edit<String>>) -> Result<Option<Edit<Timestamp>>, WriteError> {
    let value = match edit {
        None => return Ok(None),
        Some(Edit::Clear) => return Ok(Some(Edit::Clear)),
        Some(Edit::Set(value)) => value.trim(),
    };
    let well_formed = match value.len() {
        4 => value.bytes().all(|b| b.is_ascii_digit()),
        10 => value.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        }),
        _ => false,
    };
    let in_range = well_formed && {
        let year: u32 = value[..4].parse().unwrap_or(0);
        let month_day = (value.len() == 10).then(|| {
            (
                value[5..7].parse::<u32>().unwrap_or(0),
                value[8..10].parse::<u32>().unwrap_or(0),
            )
        });
        year >= 1000
            && month_day.is_none_or(|(month, day)| {
                (1..=12).contains(&month) && (1..=days_in_month(year, month)).contains(&day)
            })
    };
    let timestamp = in_range.then(|| Timestamp::from_str(value).ok()).flatten();
    match timestamp {
        Some(timestamp) => Ok(Some(Edit::Set(timestamp))),
        None => Err(invalid(TagField::Year, InvalidReason::DateFormat)),
    }
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn cover(edit: &Option<Edit<CoverImage>>) -> Result<Option<Edit<Cover>>, WriteError> {
    let image = match edit {
        None => return Ok(None),
        Some(Edit::Clear) => return Ok(Some(Edit::Clear)),
        Some(Edit::Set(image)) => image,
    };
    let field = TagField::FrontCover;
    if image.data.is_empty() {
        return Err(invalid(field, InvalidReason::CoverEmpty));
    }
    if image.data.len() > MAX_COVER_BYTES {
        return Err(invalid(field, InvalidReason::CoverTooLarge));
    }
    let (mime, magic): (MimeType, &[u8]) = match image.mime {
        CoverMime::Jpeg => (MimeType::Jpeg, &[0xFF, 0xD8, 0xFF]),
        CoverMime::Png => (MimeType::Png, &[0x89, b'P', b'N', b'G']),
    };
    if !image.data.starts_with(magic) {
        return Err(invalid(field, InvalidReason::CoverNotThatFormat));
    }
    let picture = Picture::unchecked(image.data.clone())
        .pic_type(PictureType::CoverFront)
        .mime_type(mime)
        .build();
    // The container formats store the image size and depth; an image that does
    // not parse cannot be described, and would not display either.
    if PictureInformation::from_picture(&picture).is_err() {
        return Err(invalid(field, InvalidReason::CoverUnreadable));
    }
    Ok(Some(Edit::Set(Cover {
        picture,
        data: image.data.clone(),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(value: &str) -> Option<Edit<String>> {
        Some(Edit::Set(value.to_owned()))
    }

    fn reason(change: &TagChange) -> (TagField, InvalidReason) {
        match validate(change) {
            Err(WriteError::InvalidChange { field, reason }) => (field, reason),
            Err(other) => panic!("another error: {other}"),
            Ok(_) => panic!("the change was accepted"),
        }
    }

    #[test]
    fn an_empty_change_is_refused() {
        assert!(matches!(
            validate(&TagChange::default()),
            Err(WriteError::NothingToWrite)
        ));
    }

    #[test]
    fn texts_are_trimmed_and_blank_ones_refused() {
        let plan = validate(&TagChange {
            title: set("  Title  "),
            ..TagChange::default()
        })
        .map_err(|e| e.to_string())
        .unwrap();
        assert_eq!(plan.title, set("Title"));
        for blank in ["", "   ", "\t"] {
            let change = TagChange {
                title: set(blank),
                ..TagChange::default()
            };
            assert_eq!(reason(&change).0, TagField::Title);
        }
        let change = TagChange {
            album: set("two\nlines"),
            ..TagChange::default()
        };
        assert_eq!(reason(&change).0, TagField::Album);
        let change = TagChange {
            comment: set("two\nlines"),
            ..TagChange::default()
        };
        assert!(validate(&change).is_ok(), "a comment may span lines");
    }

    #[test]
    fn names_refuse_semicolons_and_drop_repeats() {
        let change = TagChange {
            artists: Some(Edit::Set(vec!["A; B".to_owned()])),
            ..TagChange::default()
        };
        assert_eq!(reason(&change).0, TagField::Artists);

        let plan = validate(&TagChange {
            genres: Some(Edit::Set(vec![
                " Rock ".to_owned(),
                "rock".to_owned(),
                "Pop".to_owned(),
            ])),
            ..TagChange::default()
        })
        .map_err(|e| e.to_string())
        .unwrap();
        assert_eq!(
            plan.genres,
            Some(Edit::Set(vec!["Rock".to_owned(), "Pop".to_owned()]))
        );
        let change = TagChange {
            genres: Some(Edit::Set(Vec::new())),
            ..TagChange::default()
        };
        assert_eq!(reason(&change).0, TagField::Genres);
    }

    #[test]
    fn numbers_and_dates_are_checked() {
        for bad in [0, 65_536] {
            let change = TagChange {
                track_number: Some(Edit::Set(bad)),
                ..TagChange::default()
            };
            assert_eq!(reason(&change).0, TagField::TrackNumber);
        }
        for good in ["2019", "2019-05-01"] {
            let change = TagChange {
                year: set(good),
                ..TagChange::default()
            };
            assert!(validate(&change).is_ok(), "{good}");
        }
        for bad in [
            "19",
            "2019-5-1",
            "2019-13-01",
            "2019-02-30",
            "abcd",
            "2019-05",
            "0999",
        ] {
            let change = TagChange {
                year: set(bad),
                ..TagChange::default()
            };
            assert_eq!(reason(&change).0, TagField::Year, "{bad}");
        }
    }

    #[test]
    fn a_cover_must_be_the_declared_image() {
        let junk = CoverImage {
            mime: CoverMime::Png,
            data: b"not an image".to_vec(),
        };
        let change = TagChange {
            front_cover: Some(Edit::Set(junk)),
            ..TagChange::default()
        };
        assert_eq!(reason(&change).0, TagField::FrontCover);
        let empty = CoverImage {
            mime: CoverMime::Jpeg,
            data: Vec::new(),
        };
        let change = TagChange {
            front_cover: Some(Edit::Set(empty)),
            ..TagChange::default()
        };
        assert_eq!(reason(&change).0, TagField::FrontCover);
    }

    #[test]
    fn the_touched_fields_are_listed_in_a_fixed_order() {
        let change = TagChange {
            comment: Some(Edit::Clear),
            title: set("T"),
            ..TagChange::default()
        };
        assert_eq!(change.fields(), vec![TagField::Title, TagField::Comment]);
        assert_eq!(TagField::AlbumArtist.as_str(), "album_artist");
    }
}
