//! The tag write path against real files in temp folders: per format, the
//! fields, the preservation of everything the request does not name, and a
//! forced failure at every step. Nothing here touches a user's files or
//! folders: every file is a copy of a committed fixture (or built from one)
//! inside a scratch directory that goes away with the test.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::flac::FlacFile;
use lofty::id3::v1::Id3v1Tag;
use lofty::mp4::Mp4File;
use lofty::mpeg::MpegFile;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::tag::{ItemKey, ItemValue, Tag, TagExt, TagItem};

use super::*;

const FIXTURE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

/// A 1x1 transparent PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

/// The smallest JPEG `lofty` can describe: an APP0 segment, a SOF0 and a scan.
const JPEG: &[u8] = &[
    0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46, 0x49, 0x46, 0x00, 0x01, 0x01, 0x00, 0x00, 0x01,
    0x00, 0x01, 0x00, 0x00, 0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x01, 0x00, 0x01, 0x01, 0x01, 0x11,
    0x00, 0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00, 0x00, 0xFF, 0xD9,
];

/// A scratch directory that does not outlive the test.
struct Scratch {
    path: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "oxitide-tag-write-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create the scratch dir");
        Self { path }
    }

    fn copy(&self, fixture: &str) -> PathBuf {
        let path = self.path.join(fixture);
        fs::copy(Path::new(FIXTURE_DIR).join(fixture), &path).expect("copy the fixture");
        path
    }

    /// A file in the scratch folder with these bytes.
    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path.join(name);
        fs::write(&path, bytes).expect("write the file");
        path
    }

    /// The temporary copies the write path may have left behind.
    fn temp_files(&self) -> Vec<String> {
        fs::read_dir(&self.path)
            .expect("list the scratch dir")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(TEMP_SUFFIX))
            .collect()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A read-only file would stop the removal.
        if let Ok(entries) = fs::read_dir(&self.path) {
            for entry in entries.filter_map(Result::ok) {
                if let Ok(metadata) = entry.metadata() {
                    let mut permissions = metadata.permissions();
                    #[allow(clippy::permissions_set_readonly_false)]
                    permissions.set_readonly(false);
                    let _ = fs::set_permissions(entry.path(), permissions);
                }
            }
        }
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn key_of(path: &Path) -> AudioKey {
    audio_key::audio_key(path).expect("the audio key")
}

fn read(path: &Path) -> (FileTags, Option<Cover>) {
    tags::read_tags_and_cover(path).expect("read the tags")
}

fn set(value: &str) -> Option<Edit<String>> {
    Some(Edit::Set(value.to_owned()))
}

fn names(values: &[&str]) -> Option<Edit<Vec<String>>> {
    Some(Edit::Set(values.iter().map(|v| (*v).to_owned()).collect()))
}

fn png() -> CoverImage {
    CoverImage {
        mime: CoverMime::Png,
        data: PNG.to_vec(),
    }
}

fn jpeg() -> CoverImage {
    CoverImage {
        mime: CoverMime::Jpeg,
        data: JPEG.to_vec(),
    }
}

/// Every field set.
fn full_change() -> TagChange {
    TagChange {
        title: set("\u{c9}dited \u{2605} Title"),
        artists: names(&["Artist One", "Artist Two"]),
        album: set("Album \u{c5}\u{c4}"),
        album_artist: set("Album Artist"),
        track_number: Some(Edit::Set(3)),
        track_total: Some(Edit::Set(12)),
        disc_number: Some(Edit::Set(1)),
        disc_total: Some(Edit::Set(2)),
        year: set("2019-05-01"),
        genres: names(&["Rock", "Pop"]),
        composer: set("Some Composer"),
        compilation: Some(Edit::Set(true)),
        comment: set("line one\nline two"),
        front_cover: Some(Edit::Set(png())),
    }
}

/// Every field cleared.
fn clear_change() -> TagChange {
    TagChange {
        title: Some(Edit::Clear),
        artists: Some(Edit::Clear),
        album: Some(Edit::Clear),
        album_artist: Some(Edit::Clear),
        track_number: Some(Edit::Clear),
        track_total: Some(Edit::Clear),
        disc_number: Some(Edit::Clear),
        disc_total: Some(Edit::Clear),
        year: Some(Edit::Clear),
        genres: Some(Edit::Clear),
        composer: Some(Edit::Clear),
        compilation: Some(Edit::Clear),
        comment: Some(Edit::Clear),
        front_cover: Some(Edit::Clear),
    }
}

fn insert(tag: &mut Tag, key: ItemKey, value: &str) {
    assert!(tag.insert_text(key, value.to_owned()), "{key:?}");
}

fn push(tag: &mut Tag, key: ItemKey, value: &str) {
    assert!(
        tag.push(TagItem::new(key, ItemValue::Text(value.to_owned()))),
        "{key:?}"
    );
}

/// Gives a file a tag with many fields, including ones the editor never
/// writes, so that "untouched" means something.
fn make_rich(path: &Path, options: WriteOptions) {
    let file = lofty::read_from_path(path).expect("lofty reads the fixture");
    let mut tag = Tag::new(file.primary_tag_type());
    insert(&mut tag, ItemKey::TrackTitle, "Old Title");
    push(&mut tag, ItemKey::TrackArtist, "Old Artist");
    insert(&mut tag, ItemKey::AlbumTitle, "Old Album");
    insert(&mut tag, ItemKey::AlbumArtist, "Old Album Artist");
    insert(&mut tag, ItemKey::TrackNumber, "7");
    insert(&mut tag, ItemKey::TrackTotal, "9");
    insert(&mut tag, ItemKey::DiscNumber, "1");
    insert(&mut tag, ItemKey::DiscTotal, "1");
    insert(&mut tag, ItemKey::RecordingDate, "1999-12-31");
    push(&mut tag, ItemKey::Genre, "Soul");
    insert(&mut tag, ItemKey::Composer, "Old Composer");
    insert(&mut tag, ItemKey::Comment, "old comment");
    insert(&mut tag, ItemKey::ReplayGainTrackGain, "-6.54 dB");
    insert(&mut tag, ItemKey::ReplayGainTrackPeak, "0.988");
    insert(&mut tag, ItemKey::ReplayGainAlbumGain, "-5.00 dB");
    insert(&mut tag, ItemKey::ReplayGainAlbumPeak, "0.955");
    insert(
        &mut tag,
        ItemKey::MusicBrainzArtistId,
        "b10bbbfc-cf9e-42e0-be17-e2c3e1d2600d",
    );
    let lyrics = if tag.tag_type() == lofty::tag::TagType::Id3v2 {
        ItemKey::UnsyncLyrics
    } else {
        ItemKey::Lyrics
    };
    insert(&mut tag, lyrics, "la la la");
    if tag.tag_type() != lofty::tag::TagType::VorbisComments {
        insert(&mut tag, ItemKey::ParentalAdvisory, "1");
    }
    tag.push_picture(
        Picture::unchecked(PNG.to_vec())
            .pic_type(PictureType::CoverFront)
            .mime_type(MimeType::Png)
            .build(),
    );
    tag.save_to_path(path, options).expect("lofty writes");
}

fn id3v23_options() -> WriteOptions {
    let mut options = WriteOptions::new();
    options.use_id3v23(true);
    options
}

/// The ID3v2 frames of an MP3.
fn frames_of(path: &Path) -> Option<id3v2::Head> {
    let mut file = fs::File::open(path).expect("open the MP3");
    id3v2::read_head(&mut file).expect("parse the ID3v2 tag")
}

// ------------------------------------------------------------ MP3 builders

fn syncsafe(n: usize) -> [u8; 4] {
    [
        ((n >> 21) & 0x7f) as u8,
        ((n >> 14) & 0x7f) as u8,
        ((n >> 7) & 0x7f) as u8,
        (n & 0x7f) as u8,
    ]
}

fn raw_frame(version: u8, id: &str, body: &[u8]) -> Vec<u8> {
    let mut frame = id.as_bytes().to_vec();
    if version == 3 {
        frame.extend_from_slice(&(body.len() as u32).to_be_bytes());
    } else {
        frame.extend_from_slice(&syncsafe(body.len()));
    }
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(body);
    frame
}

fn latin1(text: &str) -> Vec<u8> {
    let mut body = vec![0u8];
    body.extend_from_slice(text.as_bytes());
    body
}

fn utf16(text: &str) -> Vec<u8> {
    let mut body = vec![1u8, 0xff, 0xfe];
    for unit in text.encode_utf16() {
        body.extend_from_slice(&unit.to_le_bytes());
    }
    body
}

fn raw_picture(kind: u8, data: &[u8]) -> Vec<u8> {
    let mut body = vec![0u8];
    body.extend_from_slice(b"image/png\0");
    body.push(kind);
    body.push(0);
    body.extend_from_slice(data);
    body
}

/// The audio of the MP3 fixture, without its tag.
fn mp3_audio() -> Vec<u8> {
    let original = fs::read(Path::new(FIXTURE_DIR).join("tone-a.mp3")).expect("read the fixture");
    assert_eq!(&original[..3], b"ID3");
    let size = ((original[6] as usize) << 21)
        | ((original[7] as usize) << 14)
        | ((original[8] as usize) << 7)
        | original[9] as usize;
    original[10 + size..].to_vec()
}

/// An ID3v2 tag in the shape real taggers write: sort frames that only
/// ID3v2.4 defines, a user text frame, lyrics, two pictures, a private frame
/// and one nobody has heard of.
fn rich_frames(version: u8) -> Vec<u8> {
    let mut frames = Vec::new();
    frames.extend(raw_frame(version, "TIT2", &utf16("Original Title")));
    frames.extend(raw_frame(version, "TPE1", &latin1("Artist One")));
    frames.extend(raw_frame(version, "TALB", &latin1("Album")));
    frames.extend(raw_frame(version, "TSOP", &latin1("Sort Artist")));
    frames.extend(raw_frame(version, "TSOA", &latin1("Sort Album")));
    frames.extend(raw_frame(version, "TSOT", &latin1("Sort Title")));
    frames.extend(raw_frame(version, "TRCK", &latin1("3/12")));
    if version == 3 {
        frames.extend(raw_frame(version, "TYER", &latin1("2019")));
    } else {
        frames.extend(raw_frame(version, "TDRC", &[&[3u8][..], b"2019"].concat()));
    }
    let mut txxx = vec![0u8];
    txxx.extend_from_slice(b"OxiCustom\0custom value");
    frames.extend(raw_frame(version, "TXXX", &txxx));
    // A comment with a descriptor, as iTunes writes: not "the comment".
    let mut itunnorm = vec![0u8];
    itunnorm.extend_from_slice(b"eng");
    itunnorm.extend_from_slice(b"iTunNORM\0 00000000");
    frames.extend(raw_frame(version, "COMM", &itunnorm));
    let mut uslt = vec![0u8];
    uslt.extend_from_slice(b"eng\0\0la la la");
    frames.extend(raw_frame(version, "USLT", &uslt));
    frames.extend(raw_frame(version, "APIC", &raw_picture(3, PNG)));
    frames.extend(raw_frame(
        version,
        "APIC",
        &raw_picture(4, b"BACK-COVER-BYTES"),
    ));
    let mut private = b"owner@example.com\0".to_vec();
    private.extend_from_slice(&[1, 2, 3, 4]);
    frames.extend(raw_frame(version, "PRIV", &private));
    frames.extend(raw_frame(version, "XYZ1", b"frame nobody knows"));
    frames
}

/// An MP3 with an ID3v2 tag of `version`, made from `frames`, then the audio.
fn mp3_with_tag(scratch: &Scratch, name: &str, version: u8, frames: &[u8]) -> PathBuf {
    let mut bytes = b"ID3".to_vec();
    bytes.extend_from_slice(&[version, 0, 0]);
    bytes.extend_from_slice(&syncsafe(frames.len() + 64));
    bytes.extend_from_slice(frames);
    bytes.extend(vec![0u8; 64]);
    bytes.extend(mp3_audio());
    scratch.file(name, &bytes)
}

/// Adds an ID3v1 tag to the end of a file.
fn add_id3v1(path: &Path, title: &str) {
    let mut tag = Id3v1Tag::new();
    lofty::tag::Accessor::set_title(&mut tag, title.to_owned());
    lofty::tag::Accessor::set_artist(&mut tag, "V1 Artist".to_owned());
    let mut file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .expect("open for ID3v1");
    tag.save_to(&mut file, WriteOptions::default())
        .expect("write ID3v1");
}

fn id3v1_of(path: &Path) -> Option<Id3v1Tag> {
    let mut file = fs::File::open(path).expect("open");
    MpegFile::read_from(&mut file, ParseOptions::new())
        .expect("read the MP3")
        .id3v1()
        .cloned()
}

/// A write that must succeed.
fn write(path: &Path, change: &TagChange) -> WriteReport {
    let key = key_of(path);
    write_tags(path, change, &key).unwrap_or_else(|error| panic!("the write failed: {error}"))
}

/// The bytes of a file whose write was refused: unchanged, and no copy.
fn assert_untouched(scratch: &Scratch, path: &Path, before: &[u8]) {
    assert_eq!(
        fs::read(path).expect("read the original"),
        before,
        "the original changed"
    );
    assert!(
        scratch.temp_files().is_empty(),
        "a temp file was left: {:?}",
        scratch.temp_files()
    );
}

// ------------------------------------------------------------- field tests

/// What `change` must read back as, for the formats that keep every field.
fn assert_full(path: &Path, report: &WriteReport) {
    let (tags, cover) = read(path);
    assert_eq!(tags.title.as_deref(), Some("\u{c9}dited \u{2605} Title"));
    assert_eq!(
        tags.artists,
        vec!["Artist One".to_owned(), "Artist Two".to_owned()]
    );
    assert_eq!(tags.album.as_deref(), Some("Album \u{c5}\u{c4}"));
    assert_eq!(tags.album_artist.as_deref(), Some("Album Artist"));
    assert_eq!(tags.track_number, Some(3));
    assert_eq!(tags.track_total, Some(12));
    assert_eq!(tags.disc_number, Some(1));
    assert_eq!(tags.disc_total, Some(2));
    assert_eq!(tags.year, Some(2019));
    assert_eq!(tags.genres, vec!["Rock".to_owned(), "Pop".to_owned()]);
    assert!(tags.compilation);
    assert_eq!(cover.as_ref().map(|c| c.data.as_slice()), Some(PNG));
    let (_, _, extras) = tags::read_as(path, FileType::from_path(path).unwrap()).unwrap();
    assert_eq!(extras.composer.as_deref(), Some("Some Composer"));
    assert_eq!(extras.comment.as_deref(), Some("line one\nline two"));
    assert_eq!(
        extras.date.map(|d| (d.year, d.month, d.day)),
        Some((2019, Some(5), Some(1)))
    );
    // The report says what the file now holds.
    assert_eq!(report.tags, tags);
    assert_eq!(
        report.cover.as_ref().map(|c| c.art.clone()),
        Some(tags::art_ref(PNG))
    );
    assert_eq!(report.fields.len(), 14);
}

fn assert_cleared(path: &Path) {
    let (tags, cover) = read(path);
    assert_eq!(tags.title, None);
    assert!(tags.artists.is_empty());
    assert_eq!(tags.album, None);
    assert_eq!(tags.album_artist, None);
    assert_eq!(tags.track_number, None);
    assert_eq!(tags.track_total, None);
    assert_eq!(tags.disc_number, None);
    assert_eq!(tags.disc_total, None);
    assert_eq!(tags.year, None);
    assert!(tags.genres.is_empty());
    assert!(!tags.compilation);
    assert!(cover.is_none());
    let (_, _, extras) = tags::read_as(path, FileType::from_path(path).unwrap()).unwrap();
    assert_eq!(extras.composer, None);
    assert_eq!(extras.comment, None);
    assert_eq!(extras.date, None);
}

/// Sets every field and then clears every field, on a file that starts bare
/// and one that starts with many tags, and checks the audio key never moves.
fn full_cycle(fixture: &str, prepare: impl Fn(&Path)) {
    let scratch = Scratch::new();
    let path = scratch.copy(fixture);
    prepare(&path);
    let key = key_of(&path);

    let report = write(&path, &full_change());
    assert_full(&path, &report);
    assert_eq!(key_of(&path), key, "{fixture}: the key moved");
    assert!(scratch.temp_files().is_empty());

    write(&path, &clear_change());
    assert_cleared(&path);
    assert_eq!(key_of(&path), key, "{fixture}: the key moved");
    assert!(scratch.temp_files().is_empty());
}

#[test]
fn flac_every_field_is_set_and_cleared() {
    full_cycle("tone-a.flac", |_| {});
    full_cycle("tone-a.flac", |path| {
        make_rich(path, WriteOptions::default())
    });
}

#[test]
fn flac_without_md5_every_field_is_set_and_cleared() {
    full_cycle("tone-a-no-md5.flac", |_| {});
}

#[test]
fn mp3_every_field_is_set_and_cleared() {
    // The fixture's own ID3v2.4 tag.
    full_cycle("tone-a.mp3", |_| {});
    full_cycle("tone-a.mp3", |path| {
        make_rich(path, WriteOptions::default())
    });
    // An ID3v2.3 tag written by `lofty`.
    full_cycle("tone-a.mp3", |path| make_rich(path, id3v23_options()));
}

#[test]
fn m4a_every_field_is_set_and_cleared() {
    full_cycle("tone-a-aac.m4a", |_| {});
    full_cycle("tone-a-aac.m4a", |path| {
        make_rich(path, WriteOptions::default())
    });
    full_cycle("tone-a-alac.m4a", |_| {});
    full_cycle("tone-a-alac.m4a", |path| {
        make_rich(path, WriteOptions::default())
    });
}

#[test]
fn ogg_vorbis_every_field_is_set_and_cleared() {
    full_cycle("tone-a.ogg", |_| {});
    full_cycle("tone-a.ogg", |path| {
        make_rich(path, WriteOptions::default())
    });
}

/// A title-only edit leaves every other field, including the ones the editor
/// never writes, as it was.
fn title_only_keeps_the_rest(fixture: &str, options: WriteOptions) {
    let scratch = Scratch::new();
    let path = scratch.copy(fixture);
    make_rich(&path, options);
    let (before, before_cover) = read(&path);
    let (_, _, before_extras) = tags::read_as(&path, FileType::from_path(&path).unwrap()).unwrap();

    write(
        &path,
        &TagChange {
            title: set("New Title"),
            ..TagChange::default()
        },
    );
    let (mut after, after_cover) = read(&path);
    let (_, _, after_extras) = tags::read_as(&path, FileType::from_path(&path).unwrap()).unwrap();
    assert_eq!(after.title.as_deref(), Some("New Title"), "{fixture}");
    after.title = before.title.clone();
    // The bitrate of some formats is derived from the file size.
    after.format.bitrate_kbps = before.format.bitrate_kbps;
    assert_eq!(after, before, "{fixture}: another field changed");
    assert_eq!(after_cover, before_cover, "{fixture}: the cover changed");
    assert_eq!(after_extras, before_extras, "{fixture}");
}

#[test]
fn a_title_edit_keeps_every_other_field() {
    title_only_keeps_the_rest("tone-a.flac", WriteOptions::default());
    title_only_keeps_the_rest("tone-a.mp3", WriteOptions::default());
    title_only_keeps_the_rest("tone-a.mp3", id3v23_options());
    title_only_keeps_the_rest("tone-a-aac.m4a", WriteOptions::default());
    title_only_keeps_the_rest("tone-a-alac.m4a", WriteOptions::default());
    title_only_keeps_the_rest("tone-a.ogg", WriteOptions::default());
}

#[test]
fn a_flac_edit_keeps_its_other_blocks_and_comment_keys() {
    let scratch = Scratch::new();
    let path = scratch.copy("tone-a.flac");
    make_rich(&path, WriteOptions::default());
    let items = |path: &Path| -> Vec<(String, String)> {
        let mut file = fs::File::open(path).unwrap();
        let flac = FlacFile::read_from(&mut file, ParseOptions::new()).unwrap();
        flac.vorbis_comments()
            .unwrap()
            .items()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect()
    };
    // Add a key nobody here owns.
    let mut file = fs::File::open(&path).unwrap();
    let mut flac = FlacFile::read_from(&mut file, ParseOptions::new()).unwrap();
    drop(file);
    flac.vorbis_comments_mut()
        .unwrap()
        .push("OXI_CUSTOM".to_owned(), "kept".to_owned());
    let mut out = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    flac.save_to(&mut out, WriteOptions::default()).unwrap();
    drop(out);
    let before = items(&path);

    write(
        &path,
        &TagChange {
            title: set("New Title"),
            ..TagChange::default()
        },
    );
    let mut expected: Vec<_> = before
        .into_iter()
        .filter(|(key, _)| !key.eq_ignore_ascii_case("TITLE"))
        .collect();
    expected.push(("TITLE".to_owned(), "New Title".to_owned()));
    let mut after = items(&path);
    after.sort();
    expected.sort();
    assert_eq!(after, expected);
}

#[test]
fn an_m4a_edit_keeps_its_free_form_and_unknown_atoms() {
    let scratch = Scratch::new();
    let path = scratch.copy("tone-a-aac.m4a");
    make_rich(&path, WriteOptions::default());
    let idents = |path: &Path| -> Vec<String> {
        let mut file = fs::File::open(path).unwrap();
        let mp4 = Mp4File::read_from(&mut file, ParseOptions::new()).unwrap();
        let mut idents: Vec<String> = mp4
            .ilst()
            .unwrap()
            .into_iter()
            .map(|atom| format!("{:?}", atom.ident()))
            .collect();
        idents.sort();
        idents
    };
    let mut file = fs::File::open(&path).unwrap();
    let mut mp4 = Mp4File::read_from(&mut file, ParseOptions::new()).unwrap();
    drop(file);
    {
        use lofty::mp4::{Atom, AtomData, AtomIdent};
        let ilst = mp4.ilst_mut().unwrap();
        ilst.insert(Atom::new(
            AtomIdent::Freeform {
                mean: "com.apple.iTunes".into(),
                name: "CUSTOMFIELD".into(),
            },
            AtomData::UTF8("custom".into()),
        ));
        ilst.insert(Atom::new(
            AtomIdent::Fourcc(*b"soaa"),
            AtomData::UTF8("Sort AA".into()),
        ));
    }
    let mut out = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    mp4.save_to(&mut out, WriteOptions::default()).unwrap();
    drop(out);
    let before = idents(&path);
    assert!(before.iter().any(|ident| ident.contains("CUSTOMFIELD")));

    write(
        &path,
        &TagChange {
            title: set("New Title"),
            artists: names(&["One", "Two"]),
            ..TagChange::default()
        },
    );
    assert_eq!(idents(&path), before, "the set of atoms changed");
}

// ------------------------------------------------------------ multi-values

#[test]
fn multi_values_are_stored_the_way_each_format_stores_them() {
    let change = TagChange {
        artists: names(&["Artist One", "Artist Two"]),
        genres: names(&["Rock", "Pop"]),
        ..TagChange::default()
    };

    // FLAC: repeated fields.
    let scratch = Scratch::new();
    let path = scratch.copy("tone-a.flac");
    write(&path, &change);
    let mut file = fs::File::open(&path).unwrap();
    let flac = FlacFile::read_from(&mut file, ParseOptions::new()).unwrap();
    let artists: Vec<_> = flac.vorbis_comments().unwrap().get_all("ARTIST").collect();
    assert_eq!(artists, vec!["Artist One", "Artist Two"]);

    // MP3 v2.4 keeps one frame with NUL-separated values.
    let scratch = Scratch::new();
    let path = scratch.copy("tone-a.mp3");
    assert_eq!(frames_of(&path).unwrap().version, 4);
    write(&path, &change);
    let head = frames_of(&path).unwrap();
    assert_eq!(head.version, 4);
    let tpe1: Vec<_> = head.frames.iter().filter(|f| &f.id == b"TPE1").collect();
    assert_eq!(tpe1.len(), 1);
    assert_eq!(
        tpe1[0].body,
        [&[3u8][..], b"Artist One\0Artist Two"].concat()
    );

    // MP3 v2.3 joins them with "; ".
    let scratch = Scratch::new();
    let path = mp3_with_tag(&scratch, "v23.mp3", 3, &rich_frames(3));
    write(&path, &change);
    let head = frames_of(&path).unwrap();
    assert_eq!(head.version, 3);
    let tpe1 = head.frames.iter().find(|f| &f.id == b"TPE1").unwrap();
    assert_eq!(tpe1.body, utf16("Artist One; Artist Two"));
    assert_eq!(
        read(&path).0.artists,
        vec!["Artist One".to_owned(), "Artist Two".to_owned()]
    );
}

// ------------------------------------------------------------------- ID3v2

#[test]
fn an_id3v23_edit_keeps_every_frame_it_does_not_own_byte_for_byte() {
    let scratch = Scratch::new();
    let path = mp3_with_tag(&scratch, "v23.mp3", 3, &rich_frames(3));
    let before = frames_of(&path).unwrap();
    assert_eq!(before.version, 3);
    let ids = |head: &id3v2::Head| -> Vec<String> {
        head.frames
            .iter()
            .map(|f| String::from_utf8_lossy(&f.id).into_owned())
            .collect()
    };
    assert!(ids(&before).contains(&"TSOP".to_owned()));

    write(
        &path,
        &TagChange {
            title: set("New Titl\u{e9} \u{2605}"),
            ..TagChange::default()
        },
    );
    let after = frames_of(&path).unwrap();
    assert_eq!(after.version, 3, "the version is kept");
    // Same frames, same order, the title in the position it had.
    assert_eq!(ids(&after), ids(&before));
    for (old, new) in before.frames.iter().zip(&after.frames) {
        if &old.id == b"TIT2" {
            assert_eq!(new.body, utf16("New Titl\u{e9} \u{2605}"));
            assert_eq!(new.body[0], 1, "v2.3 text is UTF-16, never UTF-8");
        } else {
            assert_eq!(old, new, "{} changed", String::from_utf8_lossy(&old.id));
        }
    }
}

#[test]
fn an_id3v24_edit_keeps_every_frame_it_does_not_own() {
    let scratch = Scratch::new();
    let path = mp3_with_tag(&scratch, "v24.mp3", 4, &rich_frames(4));
    let before = frames_of(&path).unwrap();
    assert_eq!(before.version, 4);

    write(
        &path,
        &TagChange {
            album: set("New Album"),
            track_number: Some(Edit::Set(5)),
            ..TagChange::default()
        },
    );
    let after = frames_of(&path).unwrap();
    assert_eq!(after.version, 4);
    for old in &before.frames {
        if matches!(&old.id, b"TALB" | b"TRCK") {
            continue;
        }
        assert!(
            after.frames.contains(old),
            "{} was lost",
            String::from_utf8_lossy(&old.id)
        );
    }
    let trck = after.frames.iter().find(|f| &f.id == b"TRCK").unwrap();
    assert_eq!(
        trck.body,
        [&[3u8][..], b"5/12"].concat(),
        "the total is kept"
    );
}

#[test]
fn a_file_without_an_id3v2_tag_gets_one_in_version_2_3() {
    let scratch = Scratch::new();
    let path = scratch.file("bare.mp3", &mp3_audio());
    assert!(frames_of(&path).is_none());
    let key = key_of(&path);

    write(&path, &full_change());
    let head = frames_of(&path).unwrap();
    assert_eq!(head.version, 3);
    for frame in &head.frames {
        if matches!(
            &frame.id,
            b"TIT2" | b"TPE1" | b"TALB" | b"TPE2" | b"TCON" | b"TCOM"
        ) {
            assert_eq!(
                frame.body[0],
                1,
                "UTF-16 in {}",
                String::from_utf8_lossy(&frame.id)
            );
        }
    }
    assert_eq!(key_of(&path), key);
    assert_eq!(
        read(&path).0.title.as_deref(),
        Some("\u{c9}dited \u{2605} Title")
    );
}

#[test]
fn an_id3v1_tag_is_updated_and_never_added() {
    let scratch = Scratch::new();
    let path = mp3_with_tag(&scratch, "v1.mp3", 3, &rich_frames(3));
    add_id3v1(&path, "Old v1 title");
    assert!(id3v1_of(&path).is_some());
    write(
        &path,
        &TagChange {
            title: set("New Title"),
            artists: Some(Edit::Clear),
            ..TagChange::default()
        },
    );
    let v1 = id3v1_of(&path).expect("the ID3v1 tag is still there");
    assert_eq!(
        lofty::tag::Accessor::title(&v1).as_deref(),
        Some("New Title")
    );
    assert_eq!(lofty::tag::Accessor::artist(&v1), None);
    assert_eq!(read(&path).0.title.as_deref(), Some("New Title"));

    // A file without one does not get one.
    let scratch = Scratch::new();
    let path = mp3_with_tag(&scratch, "nov1.mp3", 3, &rich_frames(3));
    write(&path, &full_change());
    assert!(id3v1_of(&path).is_none());
    let bytes = fs::read(&path).unwrap();
    assert_ne!(&bytes[bytes.len() - 128..bytes.len() - 125], b"TAG");
}

#[test]
fn id3v2_tags_that_cannot_be_kept_as_they_are_are_refused() {
    // ID3v2.2 would have to be converted.
    let scratch = Scratch::new();
    let mut v22 = b"ID3".to_vec();
    v22.extend_from_slice(&[2, 0, 0]);
    v22.extend_from_slice(&syncsafe(16));
    v22.extend(vec![0u8; 16]);
    v22.extend(mp3_audio());
    let path = scratch.file("v22.mp3", &v22);
    let before = fs::read(&path).unwrap();
    let key = key_of(&path);
    let error = write_tags(&path, &full_change(), &key).unwrap_err();
    assert!(matches!(error, WriteError::UnsupportedTag(_)), "{error}");
    assert_untouched(&scratch, &path, &before);

    // A tag-level unsynchronisation flag changes what frame sizes mean.
    let scratch = Scratch::new();
    let mut unsync = b"ID3".to_vec();
    unsync.extend_from_slice(&[3, 0, 0x80]);
    unsync.extend_from_slice(&syncsafe(16));
    unsync.extend(vec![0u8; 16]);
    unsync.extend(mp3_audio());
    let path = scratch.file("unsync.mp3", &unsync);
    let before = fs::read(&path).unwrap();
    let error = write_tags(&path, &full_change(), &key).unwrap_err();
    assert!(matches!(error, WriteError::UnsupportedTag(_)), "{error}");
    assert_untouched(&scratch, &path, &before);

    // A frame that claims more bytes than the tag has.
    let scratch = Scratch::new();
    let mut frames = raw_frame(3, "TIT2", &latin1("x"));
    frames[7] = 0xFF;
    let path = mp3_with_tag(&scratch, "damaged.mp3", 3, &frames);
    let before = fs::read(&path).unwrap();
    let error = write_tags(&path, &full_change(), &key).unwrap_err();
    assert!(matches!(error, WriteError::UnsupportedTag(_)), "{error}");
    assert_untouched(&scratch, &path, &before);
}

#[test]
fn the_comment_edit_leaves_described_comments_alone() {
    let scratch = Scratch::new();
    let path = mp3_with_tag(&scratch, "comm.mp3", 3, &rich_frames(3));
    let before = frames_of(&path).unwrap();
    write(
        &path,
        &TagChange {
            comment: set("my comment"),
            ..TagChange::default()
        },
    );
    let after = frames_of(&path).unwrap();
    let described = before.frames.iter().find(|f| &f.id == b"COMM").unwrap();
    assert!(after.frames.contains(described), "iTunNORM was lost");
    assert_eq!(after.frames.iter().filter(|f| &f.id == b"COMM").count(), 2);
    let (_, _, extras) = tags::read_as(&path, FileType::Mpeg).unwrap();
    assert_eq!(extras.comment.as_deref(), Some("my comment"));

    write(
        &path,
        &TagChange {
            comment: Some(Edit::Clear),
            ..TagChange::default()
        },
    );
    let cleared = frames_of(&path).unwrap();
    assert!(cleared.frames.contains(described));
    assert_eq!(
        cleared.frames.iter().filter(|f| &f.id == b"COMM").count(),
        1
    );
}

#[test]
fn a_date_replaces_the_frames_of_the_other_date_form() {
    // A v2.3 tag with a full date as TYER + TDAT + TIME.
    let scratch = Scratch::new();
    let mut frames = raw_frame(3, "TYER", &latin1("1999"));
    frames.extend(raw_frame(3, "TDAT", &latin1("3112")));
    frames.extend(raw_frame(3, "TIME", &latin1("2359")));
    let path = mp3_with_tag(&scratch, "date.mp3", 3, &frames);
    write(
        &path,
        &TagChange {
            year: set("2019"),
            ..TagChange::default()
        },
    );
    let head = frames_of(&path).unwrap();
    let ids: Vec<_> = head.frames.iter().map(|f| f.id).collect();
    assert_eq!(ids, vec![*b"TYER"], "the old day and time are gone");

    write(
        &path,
        &TagChange {
            year: set("2019-05-01"),
            ..TagChange::default()
        },
    );
    let head = frames_of(&path).unwrap();
    let ids: Vec<_> = head.frames.iter().map(|f| f.id).collect();
    assert_eq!(ids, vec![*b"TYER", *b"TDAT"]);
    let tdat = head.frames.iter().find(|f| &f.id == b"TDAT").unwrap();
    assert_eq!(tdat.body, utf16("0105"), "DDMM");
}

// ------------------------------------------------------------ number pairs

#[test]
fn numbers_and_totals_merge_with_what_the_file_has() {
    for (fixture, options) in [
        ("tone-a.flac", WriteOptions::default()),
        ("tone-a.mp3", WriteOptions::default()),
        ("tone-a.mp3", id3v23_options()),
        ("tone-a-aac.m4a", WriteOptions::default()),
        ("tone-a.ogg", WriteOptions::default()),
    ] {
        let scratch = Scratch::new();
        let path = scratch.copy(fixture);
        make_rich(&path, options); // track 7 of 9, disc 1 of 1

        write(
            &path,
            &TagChange {
                track_number: Some(Edit::Set(2)),
                ..TagChange::default()
            },
        );
        let tags = read(&path).0;
        assert_eq!(
            (tags.track_number, tags.track_total),
            (Some(2), Some(9)),
            "{fixture}"
        );
        assert_eq!(
            (tags.disc_number, tags.disc_total),
            (Some(1), Some(1)),
            "{fixture}"
        );

        write(
            &path,
            &TagChange {
                track_total: Some(Edit::Clear),
                ..TagChange::default()
            },
        );
        let tags = read(&path).0;
        assert_eq!(
            (tags.track_number, tags.track_total),
            (Some(2), None),
            "{fixture}"
        );

        write(
            &path,
            &TagChange {
                track_number: Some(Edit::Clear),
                ..TagChange::default()
            },
        );
        let tags = read(&path).0;
        assert_eq!(
            (tags.track_number, tags.track_total),
            (None, None),
            "{fixture}"
        );
        assert_eq!(
            (tags.disc_number, tags.disc_total),
            (Some(1), Some(1)),
            "{fixture}"
        );
    }
}

#[test]
fn a_total_without_a_number_and_a_number_above_its_total_are_refused() {
    let scratch = Scratch::new();
    let path = scratch.copy("tone-a.flac");
    let before = fs::read(&path).unwrap();
    let key = key_of(&path);
    for change in [
        TagChange {
            track_total: Some(Edit::Set(12)),
            ..TagChange::default()
        },
        TagChange {
            track_number: Some(Edit::Set(13)),
            track_total: Some(Edit::Set(12)),
            ..TagChange::default()
        },
        TagChange {
            disc_number: Some(Edit::Clear),
            disc_total: Some(Edit::Set(2)),
            ..TagChange::default()
        },
    ] {
        let error = write_tags(&path, &change, &key).unwrap_err();
        assert!(matches!(error, WriteError::InvalidChange { .. }), "{error}");
        assert_untouched(&scratch, &path, &before);
    }
}

// ------------------------------------------------------------------- covers

#[test]
fn a_cover_is_set_replaced_and_cleared_in_every_format() {
    for fixture in ["tone-a.flac", "tone-a.mp3", "tone-a-aac.m4a", "tone-a.ogg"] {
        let scratch = Scratch::new();
        let path = scratch.copy(fixture);
        assert!(read(&path).1.is_none(), "{fixture} starts without a cover");

        write(
            &path,
            &TagChange {
                front_cover: Some(Edit::Set(png())),
                ..TagChange::default()
            },
        );
        assert_eq!(read(&path).1.unwrap().data, PNG, "{fixture}");

        write(
            &path,
            &TagChange {
                front_cover: Some(Edit::Set(jpeg())),
                ..TagChange::default()
            },
        );
        let cover = read(&path).1.unwrap();
        assert_eq!(cover.data, JPEG, "{fixture}: the old cover was replaced");
        assert_eq!(cover.mime, "image/jpeg", "{fixture}");

        write(
            &path,
            &TagChange {
                front_cover: Some(Edit::Clear),
                ..TagChange::default()
            },
        );
        assert!(read(&path).1.is_none(), "{fixture}: the cover is gone");
    }
}

#[test]
fn setting_a_cover_keeps_the_other_pictures_of_an_mp3() {
    let scratch = Scratch::new();
    let path = mp3_with_tag(&scratch, "pics.mp3", 3, &rich_frames(3));
    let before = frames_of(&path).unwrap();
    write(
        &path,
        &TagChange {
            front_cover: Some(Edit::Set(jpeg())),
            ..TagChange::default()
        },
    );
    let after = frames_of(&path).unwrap();
    let back = before
        .frames
        .iter()
        .find(|f| &f.id == b"APIC" && f.body.windows(4).any(|w| w == [4, 0, b'B', b'A']))
        .or_else(|| before.frames.iter().filter(|f| &f.id == b"APIC").nth(1))
        .unwrap();
    assert!(after.frames.contains(back), "the back cover was lost");
    assert_eq!(read(&path).1.unwrap().data, JPEG);
}

// ----------------------------------------------------------- refusals first

#[test]
fn a_meta_key_is_refused_before_anything_is_opened() {
    let scratch = Scratch::new();
    let path = scratch.copy("tone-a.flac");
    let before = fs::read(&path).unwrap();
    let meta = AudioKey::meta(std::time::Duration::from_secs(1), "t", "a", "b");
    let error = write_tags(&path, &full_change(), &meta).unwrap_err();
    assert!(matches!(error, WriteError::NotReliable), "{error}");
    assert_untouched(&scratch, &path, &before);
}

#[test]
fn formats_the_editor_does_not_verify_are_refused() {
    for fixture in ["tone-a.wav", "tone-a.aiff"] {
        let scratch = Scratch::new();
        let path = scratch.copy(fixture);
        let before = fs::read(&path).unwrap();
        let error = write_tags(&path, &full_change(), &key_of(&path)).unwrap_err();
        assert!(
            matches!(error, WriteError::UnsupportedFormat),
            "{fixture}: {error}"
        );
        assert_untouched(&scratch, &path, &before);
    }
}

#[test]
fn an_invalid_or_empty_request_opens_nothing() {
    let scratch = Scratch::new();
    let path = scratch.copy("tone-a.flac");
    let before = fs::read(&path).unwrap();
    let key = key_of(&path);
    assert!(matches!(
        write_tags(&path, &TagChange::default(), &key),
        Err(WriteError::NothingToWrite)
    ));
    let bad = TagChange {
        year: set("19"),
        ..TagChange::default()
    };
    assert!(matches!(
        write_tags(&path, &bad, &key),
        Err(WriteError::InvalidChange {
            field: TagField::Year,
            ..
        })
    ));
    assert_untouched(&scratch, &path, &before);
}

#[test]
fn a_file_that_is_not_audio_is_refused() {
    let scratch = Scratch::new();
    let path = scratch.file("notes.flac", b"this is not audio\n");
    let before = fs::read(&path).unwrap();
    let key = key_of(&scratch.copy("tone-a.flac"));
    let error = write_tags(&path, &full_change(), &key).unwrap_err();
    assert!(matches!(error, WriteError::Unreadable(_)), "{error}");
    assert_untouched(&scratch, &path, &before);
}

#[test]
fn a_read_only_file_is_refused() {
    let scratch = Scratch::new();
    let path = scratch.copy("tone-a.flac");
    let key = key_of(&path);
    let before = fs::read(&path).unwrap();
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions).unwrap();
    let error = write_tags(&path, &full_change(), &key).unwrap_err();
    assert!(matches!(error, WriteError::ReadOnly), "{error}");
    assert_untouched(&scratch, &path, &before);
}

#[test]
fn a_volume_without_room_refuses_the_write() {
    let scratch = Scratch::new();
    let path = scratch.copy("tone-a.flac");
    let before = fs::read(&path).unwrap();
    let policy = WritePolicy {
        free_space_margin: u64::MAX / 2,
        ..WritePolicy::default()
    };
    let error = write_tags_with(&path, &full_change(), &key_of(&path), &policy).unwrap_err();
    assert!(matches!(error, WriteError::NoSpace { .. }), "{error}");
    assert_untouched(&scratch, &path, &before);
}

#[test]
fn a_second_write_of_the_same_file_is_busy() {
    let scratch = Scratch::new();
    let path = scratch.copy("tone-a.flac");
    let before = fs::read(&path).unwrap();
    let held = InFlight::acquire(&path).unwrap();
    let error = write_tags(&path, &full_change(), &key_of(&path)).unwrap_err();
    assert!(matches!(error, WriteError::Busy), "{error}");
    drop(held);
    assert_untouched(&scratch, &path, &before);
    write(&path, &full_change());
}

#[test]
fn a_stale_copy_of_a_crashed_write_is_replaced_and_gone_afterwards() {
    let scratch = Scratch::new();
    let path = scratch.copy("tone-a.flac");
    let stale = temp_path(&path).unwrap();
    fs::write(&stale, b"half a file").unwrap();
    write(&path, &full_change());
    assert!(!stale.exists());
    assert!(scratch.temp_files().is_empty());
}

#[test]
fn the_copy_is_named_the_way_the_scan_recognises_it() {
    let scratch = Scratch::new();
    let path = scratch.path.join("My Song (Live) [2019].flac");
    let temp = temp_path(&path).unwrap();
    let name = temp.file_name().unwrap().to_str().unwrap();
    assert_eq!(name, ".My Song (Live) [2019].flac.oxitide-tmp");
    assert_eq!(
        crate::scan::leftover_temp(name),
        Some("My Song (Live) [2019].flac")
    );
    assert_eq!(temp.parent(), path.parent());
}

// ----------------------------------------------------- a failure at each step

/// Runs a write with a hook that fails one step, and checks the original is
/// byte-identical and no copy is left.
fn fails_at(hooks: Hooks<'_>, fixture: &str) -> WriteError {
    let scratch = Scratch::new();
    let path = scratch.copy(fixture);
    let before = fs::read(&path).unwrap();
    let key = key_of(&path);
    let error = write_inner(&path, &full_change(), &key, &WritePolicy::default(), &hooks)
        .expect_err("the write should have failed");
    assert_untouched(&scratch, &path, &before);
    error
}

#[test]
fn a_failed_copy_leaves_the_original_alone() {
    // The copy step fails for real: a folder sits at the copy's name.
    let scratch = Scratch::new();
    let path = scratch.copy("tone-a.flac");
    let before = fs::read(&path).unwrap();
    let blocker = temp_path(&path).unwrap();
    fs::create_dir(&blocker).unwrap();
    let error = write_tags(&path, &full_change(), &key_of(&path)).unwrap_err();
    assert!(
        matches!(
            error,
            WriteError::Io {
                step: WriteStep::Copy,
                ..
            }
        ),
        "{error}"
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(blocker.is_dir(), "the user's folder must not be touched");

    // A copy that fails once it exists is deleted again.
    let error = fails_at(
        Hooks {
            after_copy: Some(&|_| Err(io::Error::other("disk gone"))),
            ..Hooks::default()
        },
        "tone-a.flac",
    );
    assert!(
        matches!(
            error,
            WriteError::Io {
                step: WriteStep::Copy,
                ..
            }
        ),
        "{error}"
    );
}

#[test]
fn a_failed_write_leaves_the_original_alone() {
    // A tag that cannot be edited fails the write step on the copy.
    let scratch = Scratch::new();
    let mut frames = raw_frame(3, "TIT2", &latin1("x"));
    frames[7] = 0xFF;
    let path = mp3_with_tag(&scratch, "damaged.mp3", 3, &frames);
    let before = fs::read(&path).unwrap();
    let error = write_tags(&path, &full_change(), &key_of(&path)).unwrap_err();
    assert!(matches!(error, WriteError::UnsupportedTag(_)), "{error}");
    assert_untouched(&scratch, &path, &before);

    // And a write step that fails after the tags were written.
    let error = fails_at(
        Hooks {
            after_edit: Some(&|_| Err(io::Error::other("flush failed"))),
            ..Hooks::default()
        },
        "tone-a.mp3",
    );
    assert!(
        matches!(
            error,
            WriteError::Io {
                step: WriteStep::Edit,
                ..
            }
        ),
        "{error}"
    );
}

/// Flips a byte in the audio of the copy, as a failing disk or a buggy writer
/// would.
fn corrupt_audio(copy: &Path) -> io::Result<()> {
    let mut bytes = fs::read(copy)?;
    let at = bytes.len() * 3 / 4;
    bytes[at] ^= 0xFF;
    fs::write(copy, bytes)
}

#[test]
fn damaged_audio_is_caught_for_every_key_method() {
    let damaged = |fixture: &str| {
        fails_at(
            Hooks {
                after_edit: Some(&corrupt_audio),
                ..Hooks::default()
            },
            fixture,
        )
    };
    // MP3 and M4A: the packet-hash key changes.
    for fixture in ["tone-a.mp3", "tone-a-aac.m4a"] {
        let error = damaged(fixture);
        assert!(
            matches!(error, WriteError::VerifyFailed(VerifyCheck::AudioKey)),
            "{fixture}: {error}"
        );
    }
    // Ogg Vorbis: the damaged packet no longer decodes.
    let error = damaged("tone-a.ogg");
    assert!(
        matches!(
            error,
            WriteError::VerifyFailed(VerifyCheck::Decode | VerifyCheck::AudioKey)
        ),
        "{error}"
    );
    // FLAC: the key is the STREAMINFO MD5 in the header, which a damaged frame
    // does not touch (V2-D32, "known limits"); the comparison of the audio
    // packets with the original's is what catches it.
    let error = damaged("tone-a.flac");
    assert!(
        matches!(error, WriteError::VerifyFailed(VerifyCheck::AudioPackets)),
        "{error}"
    );
}
#[test]
fn a_field_that_does_not_read_back_fails_the_verification() {
    // The hook changes the title behind the writer's back.
    let retitle = |copy: &Path| -> io::Result<()> {
        let mut file = fs::File::open(copy)?;
        let mut flac = FlacFile::read_from(&mut file, ParseOptions::new()).unwrap();
        drop(file);
        flac.vorbis_comments_mut()
            .unwrap()
            .insert("TITLE".to_owned(), "Something Else".to_owned());
        let mut out = fs::OpenOptions::new().read(true).write(true).open(copy)?;
        flac.save_to(&mut out, WriteOptions::default()).unwrap();
        Ok(())
    };
    let error = fails_at(
        Hooks {
            after_edit: Some(&retitle),
            ..Hooks::default()
        },
        "tone-a.flac",
    );
    assert!(
        matches!(
            error,
            WriteError::VerifyFailed(VerifyCheck::Field(TagField::Title))
        ),
        "{error}"
    );
}

#[test]
fn a_field_the_request_did_not_touch_must_not_change() {
    // The hook drops the ReplayGain of the copy.
    let drop_gain = |copy: &Path| -> io::Result<()> {
        let mut file = fs::File::open(copy)?;
        let mut flac = FlacFile::read_from(&mut file, ParseOptions::new()).unwrap();
        drop(file);
        flac.vorbis_comments_mut()
            .unwrap()
            .remove("REPLAYGAIN_TRACK_GAIN")
            .for_each(drop);
        let mut out = fs::OpenOptions::new().read(true).write(true).open(copy)?;
        flac.save_to(&mut out, WriteOptions::default()).unwrap();
        Ok(())
    };
    let scratch = Scratch::new();
    let path = scratch.copy("tone-a.flac");
    make_rich(&path, WriteOptions::default());
    let before = fs::read(&path).unwrap();
    let key = key_of(&path);
    let error = write_inner(
        &path,
        &full_change(),
        &key,
        &WritePolicy::default(),
        &Hooks {
            after_edit: Some(&drop_gain),
            ..Hooks::default()
        },
    )
    .unwrap_err();
    assert!(
        matches!(
            error,
            WriteError::VerifyFailed(VerifyCheck::Untouched("replay_gain"))
        ),
        "{error}"
    );
    assert_untouched(&scratch, &path, &before);
}

#[test]
fn a_key_that_is_not_the_files_is_stale() {
    let scratch = Scratch::new();
    let path = scratch.copy("tone-a.flac");
    let before = fs::read(&path).unwrap();
    let other = key_of(&scratch.copy("tone-b.flac"));
    let error = write_tags(&path, &full_change(), &other).unwrap_err();
    assert!(matches!(error, WriteError::Stale), "{error}");
    assert_untouched(&scratch, &path, &before);

    let mp3 = scratch.copy("tone-a.mp3");
    let before = fs::read(&mp3).unwrap();
    let other = key_of(&scratch.copy("tone-b.mp3"));
    let error = write_tags(&mp3, &full_change(), &other).unwrap_err();
    assert!(matches!(error, WriteError::Stale), "{error}");
    assert_untouched(&scratch, &mp3, &before);
}

#[test]
fn a_failed_replace_leaves_the_original_alone() {
    let error = fails_at(
        Hooks {
            before_replace: Some(&|_| Err(io::Error::other("replace refused"))),
            ..Hooks::default()
        },
        "tone-a-aac.m4a",
    );
    assert!(
        matches!(
            error,
            WriteError::Io {
                step: WriteStep::Replace,
                ..
            }
        ),
        "{error}"
    );
}

#[test]
fn the_decode_check_rejects_what_does_not_decode() {
    let scratch = Scratch::new();
    let good = scratch.copy("tone-a.mp3");
    assert!(verify::decodes(&good, Some("mp3")).is_ok());
    for fixture in [
        "tone-a.flac",
        "tone-a-aac.m4a",
        "tone-a-alac.m4a",
        "tone-a.ogg",
    ] {
        let path = scratch.copy(fixture);
        let extension = path.extension().and_then(|e| e.to_str());
        assert!(verify::decodes(&path, extension).is_ok(), "{fixture}");
    }
    let junk = scratch.file("junk.mp3", &[0x13; 4096]);
    assert!(verify::decodes(&junk, Some("mp3")).is_err());
    let empty = scratch.file("empty.flac", b"fLaC");
    assert!(verify::decodes(&empty, Some("flac")).is_err());
}

#[test]
fn a_field_another_tag_still_holds_cannot_be_cleared_and_the_file_is_left_alone() {
    // The app reads the first tag that has a field: with the title also in an
    // APE tag, clearing it from the ID3v2 tag would not clear it for the user.
    let scratch = Scratch::new();
    let path = mp3_with_tag(&scratch, "ape.mp3", 3, &rich_frames(3));
    let mut ape = Tag::new(lofty::tag::TagType::Ape);
    insert(&mut ape, ItemKey::TrackTitle, "Title in the APE tag");
    ape.save_to_path(&path, WriteOptions::default()).unwrap();
    let before = fs::read(&path).unwrap();
    let key = key_of(&path);

    let error = write_tags(
        &path,
        &TagChange {
            title: Some(Edit::Clear),
            ..TagChange::default()
        },
        &key,
    )
    .unwrap_err();
    assert!(
        matches!(
            error,
            WriteError::VerifyFailed(VerifyCheck::Field(TagField::Title))
        ),
        "{error}"
    );
    assert_untouched(&scratch, &path, &before);

    // Setting it works, and the APE tag is still there afterwards.
    write(
        &path,
        &TagChange {
            title: set("New Title"),
            ..TagChange::default()
        },
    );
    let mut file = fs::File::open(&path).unwrap();
    let mpeg = MpegFile::read_from(&mut file, ParseOptions::new()).unwrap();
    assert!(mpeg.ape().is_some(), "the APE tag was lost");
}

#[test]
fn an_id3v24_tag_with_an_extended_header_and_a_footer_is_rewritten_without_them() {
    let scratch = Scratch::new();
    let frames = rich_frames(4);
    // Extended header: size 6 (syncsafe, includes itself), one flag byte, flags.
    let mut body = vec![0, 0, 0, 6, 1, 0];
    body.extend_from_slice(&frames);
    body.extend(vec![0u8; 32]);
    let mut bytes = b"ID3".to_vec();
    bytes.extend_from_slice(&[4, 0, 0x40 | 0x10]);
    bytes.extend_from_slice(&syncsafe(body.len()));
    bytes.extend_from_slice(&body);
    // The footer repeats the header, with the identifier reversed.
    bytes.extend_from_slice(b"3DI");
    bytes.extend_from_slice(&[4, 0, 0x40 | 0x10]);
    bytes.extend_from_slice(&syncsafe(body.len()));
    bytes.extend(mp3_audio());
    let path = scratch.file("footer.mp3", &bytes);
    let before = frames_of(&path).unwrap();
    assert_eq!(before.frames.len(), 15, "the extended header is skipped");
    let key = key_of(&path);

    write(
        &path,
        &TagChange {
            title: set("New Title"),
            ..TagChange::default()
        },
    );
    let after = frames_of(&path).unwrap();
    assert_eq!(after.version, 4);
    let written = fs::read(&path).unwrap();
    assert_eq!(written[5], 0, "no extended header, no footer, no flags");
    for old in &before.frames {
        if &old.id != b"TIT2" {
            assert!(
                after.frames.contains(old),
                "{} lost",
                String::from_utf8_lossy(&old.id)
            );
        }
    }
    assert_eq!(key_of(&path), key, "the audio after the footer is intact");
}

// ---------------------------------------------------- a replace that failed

#[test]
fn a_failed_replace_never_deletes_the_only_copy_of_a_file() {
    let scratch = Scratch::new();

    // The original is still there: the copy is only a copy.
    let original = scratch.file("a.flac", b"original");
    let copy = scratch.file(".a.flac.oxitide-tmp", b"verified copy");
    assert_eq!(
        settle_failed_replace(&original, &copy),
        Aftermath::OriginalIntact
    );
    assert_eq!(fs::read(&original).unwrap(), b"original");
    assert!(copy.exists(), "the guard, not this decision, deletes it");

    // `ReplaceFileW` error 1176: the original is gone, the copy is complete.
    fs::remove_file(&original).unwrap();
    assert_eq!(settle_failed_replace(&original, &copy), Aftermath::Restored);
    assert_eq!(fs::read(&original).unwrap(), b"verified copy");
    assert!(!copy.exists());

    // The original is gone and the copy cannot take its place: it is kept.
    let missing_folder = scratch.path.join("no-such-folder").join("b.flac");
    let copy = scratch.file(".b.flac.oxitide-tmp", b"verified copy");
    assert_eq!(
        settle_failed_replace(&missing_folder, &copy),
        Aftermath::CopyKept
    );
    assert!(copy.exists());
}

#[test]
fn a_scan_does_not_delete_the_copy_of_a_write_that_is_running() {
    let scratch = Scratch::new();
    let library = scratch.path.join("Music");
    fs::create_dir_all(&library).unwrap();
    let song = library.join("one.flac");
    fs::copy(Path::new(FIXTURE_DIR).join("tone-a.flac"), &song).unwrap();
    let copy = temp_path(&song).unwrap();
    fs::write(&copy, b"a write is filling this").unwrap();

    struct One(PathBuf);
    impl crate::volume::VolumeLookup for One {
        fn volumes(&self) -> Result<Vec<crate::volume::VolumeInfo>, crate::volume::VolumeError> {
            Ok(vec![crate::volume::VolumeInfo {
                id: Some(crate::volume::VolumeId::from_stored("fake:v1")),
                mount_point: self.0.clone(),
                label: None,
                kind: crate::volume::VolumeKind::Removable,
            }])
        }

        fn locate(
            &self,
            path: &Path,
        ) -> Result<crate::volume::VolumeLocation, crate::volume::VolumeError> {
            Err(crate::volume::VolumeError::NoVolume(
                path.display().to_string(),
            ))
        }
    }
    let lookup = One(scratch.path.clone());
    let root = crate::volume::LibraryRoot {
        volume: crate::volume::VolumeId::from_stored("fake:v1"),
        path_in_volume: "Music".to_owned(),
        label: None,
    };
    let index = Index::open(scratch.path.join("local.db")).unwrap().index;
    let scan_once = || {
        crate::scan::scan(
            &index,
            std::slice::from_ref(&root),
            &lookup,
            &crate::scan::ScanOptions::default(),
            &mut crate::scan::NoopObserver,
        )
    };

    let running = InFlight::acquire(&song).unwrap();
    let report = scan_once();
    assert_eq!(report.leftovers_removed, 0, "{:?}", report.failures);
    assert!(copy.exists(), "the copy of a running write was deleted");
    drop(running);

    let report = scan_once();
    assert_eq!(report.leftovers_removed, 1, "{:?}", report.failures);
    assert!(!copy.exists());
}

// ------------------------------------------------------------ ID3v1-only MP3

#[test]
fn an_mp3_with_only_an_id3v1_tag_is_edited_through_both_tags() {
    let scratch = Scratch::new();
    let path = scratch.file("v1only.mp3", &mp3_audio());
    let mut tag = Id3v1Tag::new();
    {
        use lofty::tag::Accessor;
        tag.set_title("V1 Title".to_owned());
        tag.set_artist("V1 Artist".to_owned());
        tag.set_album("V1 Album".to_owned());
        tag.set_comment("V1 comment".to_owned());
        tag.set_track(5);
        tag.set_genre("Rock".to_owned());
        tag.set_date(lofty::tag::items::Timestamp {
            year: 2001,
            ..Default::default()
        });
    }
    let mut file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    tag.save_to(&mut file, WriteOptions::default()).unwrap();
    drop(file);
    assert!(frames_of(&path).is_none());
    let (before, _) = read(&path);
    assert_eq!(before.title.as_deref(), Some("V1 Title"));
    assert_eq!(before.track_number, Some(5));
    let key = key_of(&path);

    // Set: an ID3v2.3 tag is added in front, the ID3v1 tag follows along.
    write(&path, &full_change());
    assert_eq!(frames_of(&path).unwrap().version, 3);
    let v1 = id3v1_of(&path).expect("the ID3v1 tag is still there");
    // ID3v1 is Latin-1: what it cannot hold becomes `?`, in that tag only.
    assert_eq!(
        lofty::tag::Accessor::title(&v1).as_deref(),
        Some("\u{c9}dited ? Title")
    );
    assert_eq!(key_of(&path), key);

    // Clear: the app reads ID3v2 first and ID3v1 for what ID3v2 lacks, so
    // every field has to go from both.
    write(&path, &clear_change());
    assert_cleared(&path);
    // `lofty` drops an ID3v1 tag that has nothing left in it.
    if let Some(v1) = id3v1_of(&path) {
        assert_eq!(lofty::tag::Accessor::title(&v1), None);
    }
    assert_eq!(key_of(&path), key);
    assert!(scratch.temp_files().is_empty());
}

// ------------------------------------------------------------- a large cover

#[test]
fn a_large_cover_is_embedded_unchanged() {
    // The JPEG constant followed by filler: a valid image header, ~300 KB.
    let mut data = JPEG.to_vec();
    let end = data.len() - 2;
    data.splice(end..end, std::iter::repeat_n(0x5A, 300 * 1024));
    for fixture in ["tone-a.flac", "tone-a.mp3", "tone-a-aac.m4a", "tone-a.ogg"] {
        let scratch = Scratch::new();
        let path = scratch.copy(fixture);
        let key = key_of(&path);
        let report = write(
            &path,
            &TagChange {
                front_cover: Some(Edit::Set(CoverImage {
                    mime: CoverMime::Jpeg,
                    data: data.clone(),
                })),
                ..TagChange::default()
            },
        );
        assert_eq!(read(&path).1.unwrap().data, data, "{fixture}");
        assert_eq!(report.cover.unwrap().size, data.len() as u64, "{fixture}");
        assert!(report.size > 300 * 1024, "{fixture}");
        assert_eq!(key_of(&path), key, "{fixture}");
    }
}

// ------------------------------------------------------------------ Windows

#[cfg(windows)]
mod windows {
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;

    const FILE_SHARE_READ: u32 = 1;
    const FILE_SHARE_WRITE: u32 = 2;

    fn quick() -> WritePolicy {
        WritePolicy {
            in_use_attempts: 3,
            in_use_delay: std::time::Duration::from_millis(10),
            ..WritePolicy::default()
        }
    }

    #[test]
    fn a_file_held_without_delete_sharing_is_in_use_and_untouched() {
        for fixture in ["tone-a.flac", "tone-a.mp3", "tone-a-aac.m4a"] {
            let scratch = Scratch::new();
            let path = scratch.copy(fixture);
            let before = fs::read(&path).unwrap();
            let key = key_of(&path);

            // Another program that opened the file and did not allow it to be
            // deleted or renamed.
            let held = fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .open(&path)
                .unwrap();
            let error = write_tags_with(&path, &full_change(), &key, &quick()).unwrap_err();
            assert!(matches!(error, WriteError::InUse), "{fixture}: {error}");
            assert_untouched(&scratch, &path, &before);

            // Let go, and the same write goes through.
            drop(held);
            write_tags_with(&path, &full_change(), &key, &quick()).unwrap();
            assert_eq!(key_of(&path), key);
        }
    }

    #[test]
    fn a_path_longer_than_260_characters_is_written() {
        let scratch = Scratch::new();
        let mut folder = scratch.path.clone();
        while folder.as_os_str().len() < 300 {
            folder.push("a-folder-with-a-rather-long-name-to-get-past-the-limit");
        }
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("long.flac");
        fs::copy(Path::new(FIXTURE_DIR).join("tone-a.flac"), &path).unwrap();
        assert!(path.as_os_str().len() > 260);
        let report = write(&path, &full_change());
        assert_eq!(report.replaced, ReplaceMethod::ReplaceFile);
        assert_eq!(
            tags::read_tags(&path).unwrap().title.as_deref(),
            Some("\u{c9}dited \u{2605} Title")
        );
        assert!(fs::read_dir(&folder)
            .unwrap()
            .filter_map(Result::ok)
            .all(|entry| !entry.file_name().to_string_lossy().ends_with(TEMP_SUFFIX)));
    }

    #[test]
    fn the_original_keeps_its_creation_time_and_attributes() {
        let scratch = Scratch::new();
        let path = scratch.copy("tone-a.flac");
        let created = fs::metadata(&path).unwrap().created().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        let report = write(&path, &full_change());
        assert_eq!(report.replaced, ReplaceMethod::ReplaceFile);
        assert_eq!(fs::metadata(&path).unwrap().created().unwrap(), created);
    }
}
