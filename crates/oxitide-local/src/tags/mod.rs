//! Tag reading for one local audio file (V2-D29, V2-D13, V2-D30).
//!
//! Everything here is a pure function of the file: no database, no directory
//! walking (except [`folder_cover`], which reads one directory), no image
//! decoding and no threads. Display strings keep the tag's spelling and join
//! several values with `", "`; only [`group`] normalises, and only for
//! grouping ids.

mod artwork;
mod group;
mod matching;

use std::collections::HashSet;
use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use lofty::config::ParseOptions;
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::flac::FlacFile;
use lofty::mp4::{Mp4Codec, Mp4File};
use lofty::ogg::tag::VorbisComments;
use lofty::ogg::VorbisFile;
use lofty::tag::items::Timestamp;
use lofty::tag::{ItemKey, Tag};
use oxitide_core::{ArtistRef, AudioFormat, ReplayGain};

pub use artwork::{art_ref, embedded_front_cover, folder_cover, Cover};
pub use group::{
    album_key, album_ref, artist_key, artist_ref, is_compilation, normalize_name, AlbumKey,
    ArtistKey,
};
pub use matching::{match_key, title_key};

/// The version of what [`read_tags_and_cover`] makes of a file. Bump it whenever the
/// same file would now read differently: the next scan then reads the tags of every
/// indexed file again, once (`root_scan`, `local.db` schema 5).
///
/// - 1: the 2.0.0 previews up to 2.0.0-3.
/// - 2: a display field keeps a repeated name once ("Foreigner", not "Foreigner,
///   Foreigner", from `ALBUMARTIST` plus `ALBUM ARTIST`).
pub const READER_VERSION: u32 = 2;

/// Why the tags of a file could not be read.
#[derive(Debug, thiserror::Error)]
pub enum TagError {
    /// The file could not be opened or read.
    #[error("cannot read audio file: {0}")]
    Io(#[from] std::io::Error),
    /// The file is not audio this build can read, or its tags are damaged.
    #[error("cannot read tags: {0}")]
    Parse(#[from] lofty::error::FileParseError),
}

/// The indexed tag fields of one audio file (V2-D29).
///
/// `artist` and `album_artist` are display strings: when the tag has several
/// values they are joined with `", "` in tag order (a repeated name once); a single value is kept
/// exactly as written (including one that contains `;`, which still splits
/// `artists`). Grouping always uses [`normalize_name`] through [`album_key`]
/// and [`artist_key`], never these strings in place.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FileTags {
    pub title: Option<String>,
    /// The display artist: all values joined with `", "` in tag order.
    pub artist: Option<String>,
    /// The credited artists, split on multi-values and `;` only.
    pub artists: Vec<String>,
    pub album: Option<String>,
    /// The display album artist: all values joined with `", "` in tag order.
    pub album_artist: Option<String>,
    pub track_number: Option<u32>,
    pub track_total: Option<u32>,
    pub disc_number: Option<u32>,
    pub disc_total: Option<u32>,
    pub year: Option<u32>,
    pub genres: Vec<String>,
    pub replay_gain: ReplayGain,
    /// `Some(true)` explicit, `Some(false)` clean, `None` when the file says
    /// nothing (or says it in a value this reader does not understand).
    pub explicit: Option<bool>,
    /// Embedded lyrics (ID3 USLT, Vorbis LYRICS/UNSYNCEDLYRICS, MP4 `©lyr`).
    pub has_lyrics: bool,
    /// The compilation flag; malformed or absent values are `false`.
    pub compilation: bool,
    /// MusicBrainz artist ids in tag order, paired with [`FileTags::artists`]
    /// only when the two lists have the same length.
    pub musicbrainz_artist_ids: Vec<String>,
    pub musicbrainz_album_artist_id: Option<String>,
    pub format: AudioFormat,
    pub duration: Duration,
    /// Whether [`embedded_front_cover`] would return a picture.
    pub has_front_cover: bool,
}

impl FileTags {
    /// The MusicBrainz artist id for `artists[index]`, when the tag has one
    /// id per artist. A tag with a different number of ids is ambiguous and
    /// contributes none (the artist name decides the grouping key instead).
    pub fn artist_mbid(&self, index: usize) -> Option<&str> {
        if self.musicbrainz_artist_ids.len() != self.artists.len() {
            return None;
        }
        self.musicbrainz_artist_ids.get(index).map(String::as_str)
    }

    /// The album grouping key for a file in `folder_key` (see [`album_key`]).
    pub fn album_key(&self, folder_key: &str) -> Option<AlbumKey> {
        group::album_key(
            self.album_artist.as_deref(),
            self.album.as_deref().unwrap_or_default(),
            folder_key,
        )
    }

    /// The compilation marker for grouping: the flag, or "Various Artists".
    pub fn is_compilation(&self) -> bool {
        group::is_compilation(self.compilation, self.album_artist.as_deref())
    }

    /// One ref per credited artist, using its MusicBrainz id when paired.
    pub fn artist_refs(&self) -> Vec<ArtistRef> {
        self.artists
            .iter()
            .enumerate()
            .filter_map(|(index, name)| {
                group::artist_key(name, self.artist_mbid(index)).map(|key| group::artist_ref(&key))
            })
            .collect()
    }
}

/// Reads the indexed tags and the embedded cover of the audio file at `path`
/// with one parse.
///
/// A file with no tags is `Ok` with empty fields; a file that is not audio
/// (or whose header cannot be parsed) is an error.
pub fn read_tags_and_cover(path: &Path) -> Result<(FileTags, Option<Cover>), TagError> {
    let opened = open(path)?;
    Ok(read_opened(&opened))
}

/// Fields the editor writes that [`FileTags`] does not carry (V2-D39), read
/// the way [`read_tags_and_cover`] reads everything else.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct EditableExtras {
    /// The first non-empty composer.
    pub composer: Option<String>,
    /// The first non-empty comment with no description (an ID3v2 `COMM`
    /// frame with a content descriptor, like iTunes' `iTunNORM`, is not the
    /// comment).
    pub comment: Option<String>,
    /// The full recording date, when the file has a parseable one.
    pub date: Option<Timestamp>,
}

/// [`read_tags_and_cover`] for a file whose name does not say what it is: the
/// tag write path reads its temporary copy (`.<name>.oxitide-tmp`) as the
/// type of the original.
pub(crate) fn read_as(
    path: &Path,
    file_type: FileType,
) -> Result<(FileTags, Option<Cover>, EditableExtras), TagError> {
    let opened = open_as(path, Some(file_type))?;
    let (tags, cover) = read_opened(&opened);
    let tags_by_priority = tags_in_priority(&opened.file);
    let extras = EditableExtras {
        composer: owned(first_text(&tags_by_priority, ItemKey::Composer)),
        comment: tags_by_priority.iter().find_map(|tag| {
            tag.get_items(ItemKey::Comment)
                .filter(|item| item.description().is_empty())
                .find_map(|item| item.value().text().filter(|text| !text.is_empty()))
                .map(str::to_owned)
        }),
        date: first_parsed(&tags_by_priority, ItemKey::RecordingDate, parse_timestamp)
            .or_else(|| first_parsed(&tags_by_priority, ItemKey::Year, parse_timestamp)),
    };
    Ok((tags, cover, extras))
}

/// Everything the tag editor shows for one file (V2-D39): the indexed fields, the
/// embedded cover and the three fields the index does not carry.
#[derive(Debug, Clone, PartialEq)]
pub struct EditableTags {
    pub tags: FileTags,
    pub cover: Option<Cover>,
    /// The first non-empty composer.
    pub composer: Option<String>,
    /// The comment with no description (see [`EditableExtras::comment`]).
    pub comment: Option<String>,
    /// The recording date the file carries: `2019-05-01` when it has a full
    /// date, else the year alone (`2019`), the two forms the editor writes.
    pub date: Option<String>,
}

/// Reads the file at `path` as the tag editor shows it. A type the editor does
/// not write still reads: its extra fields are `None`.
pub fn read_editable(path: &Path) -> Result<EditableTags, TagError> {
    let Some(file_type) = FileType::from_path(path) else {
        let (tags, cover) = read_tags_and_cover(path)?;
        return Ok(EditableTags {
            tags,
            cover,
            composer: None,
            comment: None,
            date: None,
        });
    };
    let (tags, cover, extras) = read_as(path, file_type)?;
    Ok(EditableTags {
        tags,
        cover,
        composer: extras.composer,
        comment: extras.comment,
        date: extras.date.as_ref().map(format_date),
    })
}

fn format_date(date: &Timestamp) -> String {
    match (date.month, date.day) {
        (Some(month), Some(day)) => format!("{:04}-{month:02}-{day:02}", date.year),
        _ => format!("{:04}", date.year),
    }
}

fn read_opened(opened: &Opened) -> (FileTags, Option<Cover>) {
    let tags = tags_in_priority(&opened.file);

    let artists = split_names(collected_texts(&tags, ItemKey::TrackArtist));
    let genres = split_names(collected_texts(&tags, ItemKey::Genre));

    let mut file_tags = FileTags {
        title: owned(first_text(&tags, ItemKey::TrackTitle)),
        artist: display_text(collected_texts(&tags, ItemKey::TrackArtist)),
        artists,
        album: owned(first_text(&tags, ItemKey::AlbumTitle)),
        album_artist: display_text(collected_texts(&tags, ItemKey::AlbumArtist)),
        track_number: first_parsed(&tags, ItemKey::TrackNumber, parse_number),
        track_total: first_parsed(&tags, ItemKey::TrackTotal, parse_number),
        disc_number: first_parsed(&tags, ItemKey::DiscNumber, parse_number),
        disc_total: first_parsed(&tags, ItemKey::DiscTotal, parse_number),
        year: first_parsed(&tags, ItemKey::RecordingDate, parse_year)
            .or_else(|| first_parsed(&tags, ItemKey::Year, parse_year)),
        genres,
        replay_gain: ReplayGain {
            track_gain_db: first_parsed(&tags, ItemKey::ReplayGainTrackGain, parse_gain),
            track_peak: first_parsed(&tags, ItemKey::ReplayGainTrackPeak, parse_gain),
            album_gain_db: first_parsed(&tags, ItemKey::ReplayGainAlbumGain, parse_gain),
            album_peak: first_parsed(&tags, ItemKey::ReplayGainAlbumPeak, parse_gain),
        },
        explicit: first_parsed(&tags, ItemKey::ParentalAdvisory, parse_explicit),
        has_lyrics: has_lyrics(&tags),
        compilation: first_text(&tags, ItemKey::FlagCompilation).is_some_and(parse_flag),
        musicbrainz_artist_ids: musicbrainz_ids(&tags, ItemKey::MusicBrainzArtistId),
        musicbrainz_album_artist_id: musicbrainz_ids(&tags, ItemKey::MusicBrainzReleaseArtistId)
            .into_iter()
            .next(),
        format: audio_format(&opened.file, opened.codec.as_deref()),
        duration: opened.file.properties().duration(),
        has_front_cover: false,
    };
    if let Some(vorbis) = &opened.vorbis {
        file_tags.track_number = vorbis.track_number;
        file_tags.track_total = vorbis.track_total;
        file_tags.disc_number = vorbis.disc_number;
        file_tags.disc_total = vorbis.disc_total;
        file_tags.explicit = vorbis.explicit;
    }

    let cover = artwork::front_or_first(&opened.file).map(artwork::cover_from);
    file_tags.has_front_cover = cover.is_some();
    (file_tags, cover)
}

/// Reads the indexed tags of the audio file at `path`.
///
/// This is [`read_tags_and_cover`] with the cover dropped. A file with no tags
/// is `Ok` with empty fields; a file that is not audio (or whose header cannot
/// be parsed) is an error.
pub fn read_tags(path: &Path) -> Result<FileTags, TagError> {
    read_tags_and_cover(path).map(|(tags, _)| tags)
}

/// A parsed file plus the extra values that only a concrete reader exposes.
struct Opened {
    file: TaggedFile,
    codec: Option<String>,
    /// Present for FLAC and Ogg Vorbis, whose `ITUNESADVISORY` comment is not
    /// in lofty's generic Vorbis map. It also carries the raw number fields,
    /// because the concrete read turns off lofty's implicit `n/total` split so
    /// an explicit total can win.
    vorbis: Option<VorbisExtras>,
}

/// What a concrete Vorbis-comment read adds beyond the generic tag.
#[derive(Debug, Default)]
struct VorbisExtras {
    explicit: Option<bool>,
    track_number: Option<u32>,
    track_total: Option<u32>,
    disc_number: Option<u32>,
    disc_total: Option<u32>,
}

impl VorbisExtras {
    fn from_comments(comments: &VorbisComments) -> Self {
        let (track_number, track_total) =
            position_pair(comments, "TRACKNUMBER", &["TRACKTOTAL", "TOTALTRACKS"]);
        let (disc_number, disc_total) =
            position_pair(comments, "DISCNUMBER", &["DISCTOTAL", "TOTALDISCS"]);
        Self {
            explicit: comments.get("ITUNESADVISORY").and_then(parse_explicit),
            track_number,
            track_total,
            disc_number,
            disc_total,
        }
    }
}

/// The current/total pair of one Vorbis number field. An explicit total key
/// wins over the `/total` part of the number field.
pub(crate) fn position_pair(
    comments: &VorbisComments,
    number_key: &str,
    total_keys: &[&str],
) -> (Option<u32>, Option<u32>) {
    let (number, slash_total) = comments
        .get(number_key)
        .map(parse_position)
        .unwrap_or((None, None));
    let explicit_total = total_keys
        .iter()
        .find_map(|key| comments.get(key))
        .and_then(parse_number);
    (number, explicit_total.or(slash_total))
}

/// `3/12` gives (3, 12), `03` gives (3, None) and `A1` gives (None, None).
fn parse_position(text: &str) -> (Option<u32>, Option<u32>) {
    match text.split_once('/') {
        Some((number, total)) => (parse_number(number), parse_number(total)),
        None => (parse_number(text), None),
    }
}

/// Opens the file and keeps the values that the generic [`TaggedFile`] drops:
/// the MP4 codec, and the ITUNESADVISORY comment and raw number fields of
/// FLAC and Ogg Vorbis. A file whose extension claims a format but cannot be
/// read as one falls back to the probing reader, which reports the real error.
fn open(path: &Path) -> Result<Opened, TagError> {
    open_as(path, FileType::from_path(path))
}

/// [`open`] with the file type given instead of taken from the name.
fn open_as(path: &Path, file_type: Option<FileType>) -> Result<Opened, TagError> {
    match file_type {
        Some(FileType::Mp4) => {
            let mut file = std::fs::File::open(path)?;
            if let Ok(mp4) = Mp4File::read_from(&mut file, ParseOptions::new()) {
                let codec = mp4.properties().codec().and_then(mp4_codec_name);
                return Ok(Opened {
                    file: mp4.into(),
                    codec: codec.map(str::to_owned),
                    vorbis: None,
                });
            }
        }
        Some(FileType::Flac) => {
            let mut file = std::fs::File::open(path)?;
            if let Ok(flac) = FlacFile::read_from(&mut file, vorbis_parse_options()) {
                let vorbis = flac.vorbis_comments().map(VorbisExtras::from_comments);
                return Ok(Opened {
                    file: flac.into(),
                    codec: None,
                    vorbis,
                });
            }
        }
        Some(FileType::Vorbis) => {
            let mut file = std::fs::File::open(path)?;
            if let Ok(vorbis_file) = VorbisFile::read_from(&mut file, vorbis_parse_options()) {
                let vorbis = Some(VorbisExtras::from_comments(vorbis_file.vorbis_comments()));
                return Ok(Opened {
                    file: vorbis_file.into(),
                    codec: None,
                    vorbis,
                });
            }
        }
        _ => {}
    }
    let file = match file_type {
        Some(file_type) => lofty::probe::Probe::open(path)?
            .set_file_type(file_type)
            .read()?,
        None => lofty::read_from_path(path)?,
    };
    Ok(Opened {
        file,
        codec: None,
        vorbis: None,
    })
}

fn vorbis_parse_options() -> ParseOptions {
    let mut options = ParseOptions::new();
    options.implicit_conversions(false);
    options
}

fn mp4_codec_name(codec: Mp4Codec) -> Option<&'static str> {
    match codec {
        Mp4Codec::AAC => Some("aac"),
        Mp4Codec::ALAC => Some("alac"),
        Mp4Codec::MP3 => Some("mp3"),
        Mp4Codec::FLAC => Some("flac"),
        _ => None,
    }
}

fn audio_format(file: &TaggedFile, mp4_codec: Option<&str>) -> AudioFormat {
    let properties = file.properties();
    AudioFormat {
        codec: mp4_codec
            .map(str::to_owned)
            .or_else(|| match file.file_type() {
                FileType::Aac => Some("aac".to_owned()),
                FileType::Aiff | FileType::Wav => Some("pcm".to_owned()),
                FileType::Flac => Some("flac".to_owned()),
                FileType::Mpeg => Some("mp3".to_owned()),
                FileType::Opus => Some("opus".to_owned()),
                FileType::Vorbis => Some("vorbis".to_owned()),
                _ => None,
            }),
        sample_rate: properties.sample_rate(),
        bit_depth: properties.bit_depth().map(u32::from),
        channels: properties.channels(),
        bitrate_kbps: properties.audio_bitrate(),
    }
}

/// The file's tags with the primary tag first. Fields are read from the first
/// tag that has them, so a WAV with both RIFF INFO and ID3v2 uses the ID3v2
/// value and only falls back to RIFF INFO for what it lacks.
fn tags_in_priority(file: &TaggedFile) -> Vec<&Tag> {
    let primary = file.primary_tag();
    let mut tags = Vec::with_capacity(file.tags().len());
    if let Some(primary) = primary {
        tags.push(primary);
    }
    for tag in file.tags() {
        if !primary.is_some_and(|primary| std::ptr::eq(primary, tag)) {
            tags.push(tag);
        }
    }
    tags
}

fn owned(value: Option<&str>) -> Option<String> {
    value.map(str::to_owned)
}

/// A display field: every tag value joined with `", "` in tag order, a value that
/// normalises to one already kept left out. A Vorbis comment often names the album
/// artist twice, as `ALBUMARTIST` and `ALBUM ARTIST`; both read as the album artist, and
/// joined they would make a second artist, "Foreigner, Foreigner".
fn display_text(values: Vec<String>) -> Option<String> {
    let mut seen = HashSet::new();
    let kept: Vec<String> = values
        .into_iter()
        .filter(|value| seen.insert(normalize_name(value)))
        .collect();
    if kept.is_empty() {
        None
    } else {
        Some(kept.join(", "))
    }
}

/// The first non-empty value of `key`, in tag priority order.
fn first_text<'a>(tags: &[&'a Tag], key: ItemKey) -> Option<&'a str> {
    for tag in tags {
        if let Some(text) = tag.get_strings(key).find(|text| !text.is_empty()) {
            return Some(text);
        }
    }
    None
}

/// All values of `key` from the first tag that has any, preserving order.
fn collected_texts(tags: &[&Tag], key: ItemKey) -> Vec<String> {
    for tag in tags {
        let values: Vec<String> = tag
            .get_strings(key)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
            .collect();
        if !values.is_empty() {
            return values;
        }
    }
    Vec::new()
}

/// The first value that parses. A malformed value in the primary tag does not
/// hide a valid one in another tag.
fn first_parsed<T>(tags: &[&Tag], key: ItemKey, parse: impl Fn(&str) -> Option<T>) -> Option<T> {
    tags.iter()
        .flat_map(|tag| tag.get_strings(key))
        .find_map(parse)
}

/// Splits multi-value fields and `;`, trims each name, drops empty names and
/// keeps the first of names that normalise to the same string. `/`, `&`, `,`
/// and "feat." are deliberately not separators (V2-D29).
pub(crate) fn split_names(values: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut names = Vec::new();
    for value in values {
        // A generic tag already splits ID3v2.4 null-separated values into
        // items; splitting again is harmless and covers a raw value.
        for part in value.split([';', '\0']) {
            let name = part.trim();
            if name.is_empty() {
                continue;
            }
            if seen.insert(normalize_name(name)) {
                names.push(name.to_owned());
            }
        }
    }
    names
}

fn has_lyrics(tags: &[&Tag]) -> bool {
    [ItemKey::Lyrics, ItemKey::UnsyncLyrics]
        .into_iter()
        .any(|key| {
            tags.iter()
                .any(|tag| tag.get_strings(key).any(|text| !text.is_empty()))
        })
}

/// MusicBrainz ids, split on the `/` (and `;`) that taggers use to join
/// several ids in one value and de-duplicated case-insensitively.
fn musicbrainz_ids(tags: &[&Tag], key: ItemKey) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut ids = Vec::new();
    for value in collected_texts(tags, key) {
        for id in value.split(['/', ';']) {
            let id = id.trim();
            if !id.is_empty() && seen.insert(id.to_ascii_lowercase()) {
                ids.push(id.to_owned());
            }
        }
    }
    ids
}

fn parse_number(text: &str) -> Option<u32> {
    text.trim().parse().ok()
}

fn parse_year(text: &str) -> Option<u32> {
    parse_timestamp(text).map(|timestamp| u32::from(timestamp.year))
}

fn parse_timestamp(text: &str) -> Option<Timestamp> {
    Timestamp::from_str(text.trim()).ok()
}

/// Parses `-6.54 dB`, `-6.54dB` and a bare `-6.54`; anything else is ignored.
fn parse_gain(text: &str) -> Option<f32> {
    let text = text.trim();
    let number = text
        .strip_suffix("dB")
        .or_else(|| text.strip_suffix("db"))
        .or_else(|| text.strip_suffix("DB"))
        .unwrap_or(text)
        .trim();
    number.parse::<f32>().ok().filter(|value| value.is_finite())
}

/// iTunes advisory values: 1/4 explicit, 0/2 clean, anything else unknown.
fn parse_explicit(text: &str) -> Option<bool> {
    match text.trim().parse::<u8>().ok()? {
        0 | 2 => Some(false),
        1 | 4 => Some(true),
        _ => None,
    }
}

fn parse_flag(text: &str) -> bool {
    matches!(text.trim(), "1") || text.trim().eq_ignore_ascii_case("true")
}
