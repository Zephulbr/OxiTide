//! V2-D29, V2-D13 and V2-D30: tag reading for one file, the artist/genre
//! splitting rules, the grouping keys and the artwork inputs.
//!
//! Every test works on a temp copy of a committed fixture, retagged with
//! `lofty`; the fixtures themselves are only read.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::flac::FlacFile;
use lofty::ogg::tag::VorbisComments;
use lofty::ogg::VorbisFile;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::tag::{ItemKey, ItemValue, Tag, TagExt, TagItem, TagType};
use oxitide_core::ReplayGain;
use oxitide_local::tags::{
    album_key, album_ref, art_ref, artist_key, artist_ref, embedded_front_cover, folder_cover,
    is_compilation, normalize_name, read_tags, read_tags_and_cover, AlbumKey, ArtistKey, TagError,
};

const FIXTURE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
const MBID_ARTIST: &str = "b10bbbfc-cf9e-42e0-be17-e2c3e1d2600d";
const MBID_ALBUM_ARTIST: &str = "65f4f0c5-ef9e-490c-aee3-909e7ae6b2ab";

fn fixture(name: &str) -> PathBuf {
    Path::new(FIXTURE_DIR).join(name)
}

/// A scratch directory that does not outlive the test. No `tempfile` crate:
/// the set of dependencies is deliberately small.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "oxitide-tags-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create the temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn copy_fixture(dir: &TempDir, name: &str) -> PathBuf {
    let path = dir.path().join(name);
    fs::copy(fixture(name), &path).expect("copy the fixture");
    path
}

/// Replaces the primary tag with a fresh one built by `change`.
fn rewrite(path: &Path, change: impl FnOnce(&mut Tag)) {
    rewrite_with(path, WriteOptions::default(), change);
}

fn rewrite_with(path: &Path, options: WriteOptions, change: impl FnOnce(&mut Tag)) {
    let file = lofty::read_from_path(path).expect("lofty reads the fixture");
    let mut tag = Tag::new(file.primary_tag_type());
    change(&mut tag);
    tag.save_to_path(path, options)
        .expect("lofty writes the tag");
}

fn insert(tag: &mut Tag, key: ItemKey, value: &str) {
    assert!(
        tag.insert_text(key, value.to_owned()),
        "{key:?} is not supported by {:?}",
        tag.tag_type()
    );
}

fn add(tag: &mut Tag, key: ItemKey, value: &str) {
    assert!(
        tag.push(TagItem::new(key, ItemValue::Text(value.to_owned()))),
        "{key:?} is not supported by {:?}",
        tag.tag_type()
    );
}

fn pictures(tag: &mut Tag) {
    tag.push_picture(picture(PictureType::CoverFront, COVER_PNG));
}

fn picture(picture_type: PictureType, data: &[u8]) -> Picture {
    Picture::unchecked(data.to_vec())
        .pic_type(picture_type)
        .mime_type(MimeType::Png)
        .build()
}

/// A 1x1 transparent PNG; only its bytes and presence matter here.
const COVER_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

fn is_vorbis(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|extension| extension.to_str()),
        Some("flac" | "ogg")
    )
}

/// Edits FLAC/Ogg comments through the concrete file type, so the write keeps
/// its native pictures. Implicit conversions are off, which leaves
/// `TRACKNUMBER=3/12` as written until `read_tags` splits it.
fn edit_vorbis_comments(path: &Path, edit: impl FnOnce(&mut VorbisComments)) {
    let mut options = ParseOptions::new();
    options.implicit_conversions(false);
    if path.extension().and_then(|extension| extension.to_str()) == Some("flac") {
        let mut file = std::fs::File::open(path).expect("open the FLAC");
        let mut flac = FlacFile::read_from(&mut file, options).expect("read the FLAC");
        if let Some(comments) = flac.vorbis_comments_mut() {
            edit(comments);
        }
        flac.save_to_path(path, WriteOptions::default())
            .expect("write the FLAC comments");
    } else {
        let mut file = std::fs::File::open(path).expect("open the Ogg file");
        let mut ogg = VorbisFile::read_from(&mut file, options).expect("read the Ogg file");
        edit(ogg.vorbis_comments_mut());
        ogg.save_to_path(path, WriteOptions::default())
            .expect("write the Ogg comments");
    }
}

fn set_advisory(path: &Path, key: &str, value: Option<&str>) {
    edit_vorbis_comments(path, |comments| {
        while comments.remove("ITUNESADVISORY").next().is_some() {}
        if let Some(value) = value {
            comments.push(key.to_owned(), value.to_owned());
        }
    });
}

fn set_positions(path: &Path, pairs: &[(&str, &str)]) {
    const MANAGED: [&str; 6] = [
        "TRACKNUMBER",
        "TRACKTOTAL",
        "TOTALTRACKS",
        "DISCNUMBER",
        "DISCTOTAL",
        "TOTALDISCS",
    ];
    edit_vorbis_comments(path, |comments| {
        for key in MANAGED {
            while comments.remove(key).next().is_some() {}
        }
        for (key, value) in pairs {
            comments.push((*key).to_owned(), (*value).to_owned());
        }
    });
}

struct FormatCase {
    fixture: &'static str,
    codec: &'static str,
    bit_depth: Option<u32>,
    explicit: Option<bool>,
    lossy: bool,
}

const FORMATS: &[FormatCase] = &[
    FormatCase {
        fixture: "tone-a.flac",
        codec: "flac",
        bit_depth: Some(16),
        explicit: Some(true),
        lossy: false,
    },
    FormatCase {
        fixture: "tone-a.mp3",
        codec: "mp3",
        bit_depth: None,
        explicit: Some(true),
        lossy: true,
    },
    FormatCase {
        fixture: "tone-a-aac.m4a",
        codec: "aac",
        bit_depth: None,
        explicit: Some(true),
        lossy: true,
    },
    FormatCase {
        fixture: "tone-a-alac.m4a",
        codec: "alac",
        bit_depth: Some(16),
        explicit: Some(true),
        lossy: false,
    },
    FormatCase {
        fixture: "tone-a.wav",
        codec: "pcm",
        bit_depth: Some(16),
        explicit: Some(true),
        lossy: false,
    },
    FormatCase {
        fixture: "tone-a.aiff",
        codec: "pcm",
        bit_depth: Some(16),
        explicit: Some(true),
        lossy: false,
    },
    FormatCase {
        fixture: "tone-a.ogg",
        codec: "vorbis",
        bit_depth: None,
        explicit: Some(true),
        lossy: true,
    },
];

/// Every indexed field, written through the generic tag API.
fn write_all_fields(tag: &mut Tag, with_explicit: bool) {
    insert(tag, ItemKey::TrackTitle, "Test Title");
    add(tag, ItemKey::TrackArtist, "AC/DC");
    insert(tag, ItemKey::AlbumTitle, "Test Album");
    insert(tag, ItemKey::AlbumArtist, "Test Album Artist");
    insert(tag, ItemKey::TrackNumber, "3");
    insert(tag, ItemKey::TrackTotal, "12");
    insert(tag, ItemKey::DiscNumber, "1");
    insert(tag, ItemKey::DiscTotal, "2");
    insert(tag, ItemKey::RecordingDate, "2019-05-01");
    add(tag, ItemKey::Genre, "Rock");
    add(tag, ItemKey::Genre, "Pop;Soul");
    insert(tag, ItemKey::ReplayGainTrackGain, "-6.54 dB");
    insert(tag, ItemKey::ReplayGainTrackPeak, "0.988");
    insert(tag, ItemKey::ReplayGainAlbumGain, "-5.00 dB");
    insert(tag, ItemKey::ReplayGainAlbumPeak, "0.955");
    if with_explicit && tag.tag_type() != TagType::VorbisComments {
        insert(tag, ItemKey::ParentalAdvisory, "1");
    }
    // ID3v2 has no generic `Lyrics` framing; USLT is its unsynchronised text.
    let lyrics = if tag.tag_type() == TagType::Id3v2 {
        ItemKey::UnsyncLyrics
    } else {
        ItemKey::Lyrics
    };
    insert(tag, lyrics, "line one\nline two");
    insert(tag, ItemKey::FlagCompilation, "1");
    insert(tag, ItemKey::MusicBrainzArtistId, MBID_ARTIST);
    insert(tag, ItemKey::MusicBrainzReleaseArtistId, MBID_ALBUM_ARTIST);
    pictures(tag);
}

#[test]
fn every_indexed_field_round_trips_per_format() {
    for case in FORMATS {
        let dir = TempDir::new();
        let path = copy_fixture(&dir, case.fixture);
        rewrite(&path, |tag| {
            write_all_fields(tag, case.explicit.is_some());
        });
        if case.explicit.is_some() && is_vorbis(&path) {
            set_advisory(&path, "ITUNESADVISORY", Some("1"));
        }

        let tags = read_tags(&path).unwrap_or_else(|err| panic!("{}: {err}", case.fixture));
        let name = case.fixture;

        assert_eq!(tags.title.as_deref(), Some("Test Title"), "{name}");
        assert_eq!(tags.artist.as_deref(), Some("AC/DC"), "{name}");
        assert_eq!(tags.artists, vec!["AC/DC".to_owned()], "{name}");
        assert_eq!(tags.album.as_deref(), Some("Test Album"), "{name}");
        assert_eq!(
            tags.album_artist.as_deref(),
            Some("Test Album Artist"),
            "{name}"
        );
        assert_eq!(tags.track_number, Some(3), "{name}");
        assert_eq!(tags.track_total, Some(12), "{name}");
        assert_eq!(tags.disc_number, Some(1), "{name}");
        assert_eq!(tags.disc_total, Some(2), "{name}");
        assert_eq!(tags.year, Some(2019), "{name}");
        assert_eq!(
            tags.genres,
            vec!["Rock".to_owned(), "Pop".to_owned(), "Soul".to_owned()],
            "{name}"
        );
        assert_eq!(tags.replay_gain.track_gain_db, Some(-6.54), "{name}");
        assert_eq!(tags.replay_gain.track_peak, Some(0.988), "{name}");
        assert_eq!(tags.replay_gain.album_gain_db, Some(-5.0), "{name}");
        assert_eq!(tags.replay_gain.album_peak, Some(0.955), "{name}");
        assert_eq!(tags.explicit, case.explicit, "{name}");
        assert!(tags.has_lyrics, "{name}");
        assert!(tags.compilation, "{name}");
        assert_eq!(
            tags.musicbrainz_artist_ids,
            vec![MBID_ARTIST.to_owned()],
            "{name}"
        );
        assert_eq!(
            tags.musicbrainz_album_artist_id.as_deref(),
            Some(MBID_ALBUM_ARTIST),
            "{name}"
        );
        assert_eq!(tags.artist_mbid(0), Some(MBID_ARTIST), "{name}");
        assert_eq!(tags.format.codec.as_deref(), Some(case.codec), "{name}");
        assert_eq!(tags.format.sample_rate, Some(8_000), "{name}");
        assert_eq!(tags.format.channels, Some(1), "{name}");
        if let Some(bit_depth) = case.bit_depth {
            assert_eq!(tags.format.bit_depth, Some(bit_depth), "{name}");
        }
        assert!(
            (800..=1_300).contains(&tags.duration.as_millis()),
            "{name}: duration {:?}",
            tags.duration
        );
        if case.lossy {
            assert!(
                tags.format.bitrate_kbps.is_some_and(|kbps| kbps > 0),
                "{name}: no bitrate"
            );
        }
        assert!(tags.has_front_cover, "{name}");
    }
}

#[test]
fn mp3_id3v23_round_trips() {
    let dir = TempDir::new();
    let path = copy_fixture(&dir, "tone-a.mp3");
    let mut options = WriteOptions::new();
    options.use_id3v23(true);
    rewrite_with(&path, options, |tag| {
        insert(tag, ItemKey::TrackTitle, "Version 2.3 title");
        insert(tag, ItemKey::TrackArtist, "AC/DC");
        insert(tag, ItemKey::AlbumTitle, "Version 2.3 album");
        insert(tag, ItemKey::AlbumArtist, "Album Artist");
        insert(tag, ItemKey::TrackNumber, "4");
        insert(tag, ItemKey::TrackTotal, "9");
        insert(tag, ItemKey::RecordingDate, "2019-05-01");
        insert(tag, ItemKey::ParentalAdvisory, "2");
        insert(tag, ItemKey::UnsyncLyrics, "words");
        insert(tag, ItemKey::FlagCompilation, "0");
    });

    let bytes = fs::read(&path).expect("read the retagged MP3");
    assert_eq!(&bytes[..3], b"ID3");
    assert_eq!(bytes[3], 3, "the tag was not written as ID3v2.3");

    let tags = read_tags(&path).expect("read the ID3v2.3 tags");
    assert_eq!(tags.title.as_deref(), Some("Version 2.3 title"));
    assert_eq!(tags.artists, vec!["AC/DC".to_owned()]);
    assert_eq!(tags.album.as_deref(), Some("Version 2.3 album"));
    assert_eq!(tags.track_number, Some(4));
    assert_eq!(tags.track_total, Some(9));
    assert_eq!(tags.year, Some(2019));
    assert_eq!(tags.explicit, Some(false));
    assert!(tags.has_lyrics);
    assert!(!tags.compilation);
}

#[test]
fn artists_split_only_on_multi_values_and_semicolons() {
    let dir = TempDir::new();
    let path = copy_fixture(&dir, "tone-a.flac");

    fn artists(path: &Path, values: &[&str]) -> Vec<String> {
        rewrite(path, |tag| {
            for value in values {
                add(tag, ItemKey::TrackArtist, value);
            }
        });
        read_tags(path).expect("read the retagged FLAC").artists
    }

    assert_eq!(artists(&path, &["AC/DC"]), vec!["AC/DC".to_owned()]);
    assert_eq!(
        artists(&path, &["Simon & Garfunkel"]),
        vec!["Simon & Garfunkel".to_owned()]
    );
    assert_eq!(
        artists(&path, &["Earth, Wind & Fire"]),
        vec!["Earth, Wind & Fire".to_owned()]
    );
    assert_eq!(artists(&path, &["A feat. B"]), vec!["A feat. B".to_owned()]);
    assert_eq!(
        artists(&path, &["A; B"]),
        vec!["A".to_owned(), "B".to_owned()]
    );
    assert_eq!(
        artists(&path, &["A ;B;"]),
        vec!["A".to_owned(), "B".to_owned()]
    );
    assert_eq!(
        artists(&path, &[" A ", "B "]),
        vec!["A".to_owned(), "B".to_owned()]
    );
    assert_eq!(
        artists(&path, &["A", "a ", "B"]),
        vec!["A".to_owned(), "B".to_owned()],
        "duplicates are compared after normalisation"
    );
    assert!(artists(&path, &[""]).is_empty(), "empty names are dropped");
}

#[test]
fn id3v24_and_mp4_repeated_artists_are_multi_values() {
    for name in ["tone-a.mp3", "tone-a-aac.m4a"] {
        let dir = TempDir::new();
        let path = copy_fixture(&dir, name);
        rewrite(&path, |tag| {
            add(tag, ItemKey::TrackArtist, "Artist One");
            add(tag, ItemKey::TrackArtist, "Artist Two");
        });
        if name.ends_with(".mp3") {
            let bytes = fs::read(&path).expect("read the retagged MP3");
            assert_eq!(bytes[3], 4, "the fixture tag was not written as ID3v2.4");
        }
        let tags = read_tags(&path).unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_eq!(
            tags.artists,
            vec!["Artist One".to_owned(), "Artist Two".to_owned()],
            "{name}"
        );
        assert_eq!(
            tags.artist.as_deref(),
            Some("Artist One, Artist Two"),
            "{name}"
        );
    }
}

#[test]
fn wav_falls_back_to_riff_info_when_id3v2_is_absent() {
    let dir = TempDir::new();
    let path = copy_fixture(&dir, "tone-a.wav");
    TagType::Id3v2
        .remove_from_path(&path, WriteOptions::default())
        .expect("remove the WAV ID3v2 tag");

    let tags = read_tags(&path).expect("read the RIFF INFO tags");
    assert_eq!(tags.artist.as_deref(), Some("OxiTide"));
    assert_eq!(tags.album.as_deref(), Some("V2 audio key fixtures"));
    assert!(tags.title.is_some(), "RIFF INFO INAM was not read");
    assert_eq!(tags.format.codec.as_deref(), Some("pcm"));
}

/// Older taggers write the album artist twice, as `ALBUMARTIST` and `ALBUM ARTIST`.
/// Both read as the album artist; the same name twice is one name, never
/// "Foreigner, Foreigner" (found on the owner's library).
#[test]
fn the_same_name_in_two_album_artist_comments_is_one_name() {
    let dir = TempDir::new();
    let path = copy_fixture(&dir, "tone-a.flac");
    rewrite(&path, |tag| {
        insert(tag, ItemKey::TrackArtist, "Foreigner");
        insert(tag, ItemKey::AlbumArtist, "Foreigner");
    });
    edit_vorbis_comments(&path, |comments| {
        comments.push("ALBUM ARTIST".to_owned(), "Foreigner".to_owned());
        comments.push("ARTIST".to_owned(), "foreigner ".to_owned());
    });
    let tags = read_tags(&path).expect("read the FLAC");
    assert_eq!(tags.album_artist.as_deref(), Some("Foreigner"));
    assert_eq!(
        tags.artist.as_deref(),
        Some("Foreigner"),
        "the first spelling stays"
    );
    assert_eq!(tags.artists, vec!["Foreigner".to_owned()]);
}

#[test]
fn display_artist_and_album_artist_join_multi_values() {
    let dir = TempDir::new();
    let path = copy_fixture(&dir, "tone-a.flac");
    rewrite(&path, |tag| {
        add(tag, ItemKey::TrackArtist, "First Artist");
        add(tag, ItemKey::TrackArtist, "Second Artist");
        add(tag, ItemKey::AlbumArtist, "Album Artist One");
        add(tag, ItemKey::AlbumArtist, "Album Artist Two");
    });
    let tags = read_tags(&path).expect("read the retagged FLAC");
    assert_eq!(tags.artist.as_deref(), Some("First Artist, Second Artist"));
    assert_eq!(
        tags.artists,
        vec!["First Artist".to_owned(), "Second Artist".to_owned()]
    );
    assert_eq!(
        tags.album_artist.as_deref(),
        Some("Album Artist One, Album Artist Two")
    );

    rewrite(&path, |tag| {
        add(tag, ItemKey::TrackArtist, "AC/DC; Simon & Garfunkel");
    });
    let tags = read_tags(&path).expect("read the retagged FLAC");
    assert_eq!(
        tags.artist.as_deref(),
        Some("AC/DC; Simon & Garfunkel"),
        "a single value stays exactly as written"
    );
    assert_eq!(
        tags.artists,
        vec!["AC/DC".to_owned(), "Simon & Garfunkel".to_owned()],
        "the same value still splits for the artist list"
    );
}

#[test]
fn genres_split_the_same_way() {
    let dir = TempDir::new();
    let path = copy_fixture(&dir, "tone-a.flac");
    rewrite(&path, |tag| {
        add(tag, ItemKey::Genre, "Rock; Pop");
        add(tag, ItemKey::Genre, "Soul; rock ");
        add(tag, ItemKey::Genre, "");
    });
    let tags = read_tags(&path).expect("read the retagged FLAC");
    assert_eq!(
        tags.genres,
        vec!["Rock".to_owned(), "Pop".to_owned(), "Soul".to_owned()]
    );
}

#[test]
fn replay_gain_reads_the_vorbis_id3_and_mp4_spellings() {
    for name in ["tone-a.flac", "tone-a.mp3", "tone-a-aac.m4a"] {
        let dir = TempDir::new();
        let path = copy_fixture(&dir, name);
        rewrite(&path, |tag| {
            insert(tag, ItemKey::ReplayGainTrackGain, "-6.54 dB");
            insert(tag, ItemKey::ReplayGainTrackPeak, "0.988");
            insert(tag, ItemKey::ReplayGainAlbumGain, "-5.00 dB");
            insert(tag, ItemKey::ReplayGainAlbumPeak, "0.955");
        });
        let tags = read_tags(&path).unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_eq!(tags.replay_gain.track_gain_db, Some(-6.54), "{name}");
        assert_eq!(tags.replay_gain.track_peak, Some(0.988), "{name}");
        assert_eq!(tags.replay_gain.album_gain_db, Some(-5.0), "{name}");
        assert_eq!(tags.replay_gain.album_peak, Some(0.955), "{name}");
    }
}

#[test]
fn replay_gain_reads_the_ape_spelling_beside_id3v2() {
    let dir = TempDir::new();
    let path = copy_fixture(&dir, "tone-a.mp3");
    // Keep only a title in ID3v2, so the ReplayGain values can only come
    // from the trailing APE tag.
    rewrite(&path, |tag| insert(tag, ItemKey::TrackTitle, "APE RG"));
    let mut ape = Tag::new(TagType::Ape);
    insert(&mut ape, ItemKey::ReplayGainTrackGain, "-6.54 dB");
    insert(&mut ape, ItemKey::ReplayGainTrackPeak, "0.988");
    insert(&mut ape, ItemKey::ReplayGainAlbumGain, "-5.00 dB");
    insert(&mut ape, ItemKey::ReplayGainAlbumPeak, "0.955");
    ape.save_to_path(&path, WriteOptions::default())
        .expect("write the APE tag");

    let tags = read_tags(&path).expect("read the APE tags");
    assert_eq!(tags.replay_gain.track_gain_db, Some(-6.54));
    assert_eq!(tags.replay_gain.track_peak, Some(0.988));
    assert_eq!(tags.replay_gain.album_gain_db, Some(-5.0));
    assert_eq!(tags.replay_gain.album_peak, Some(0.955));
}

#[test]
fn malformed_replay_gain_is_ignored() {
    for name in ["tone-a.flac", "tone-a.mp3", "tone-a-aac.m4a"] {
        let dir = TempDir::new();
        let path = copy_fixture(&dir, name);
        rewrite(&path, |tag| {
            insert(tag, ItemKey::ReplayGainTrackGain, "loud");
            insert(tag, ItemKey::ReplayGainTrackPeak, "NaN");
            insert(tag, ItemKey::ReplayGainAlbumGain, "1e999");
            insert(tag, ItemKey::ReplayGainAlbumPeak, "");
        });
        let tags = read_tags(&path).unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_eq!(tags.replay_gain, ReplayGain::default(), "{name}");
    }
}

#[test]
fn year_comes_from_a_year_or_a_full_date_and_ignores_garbage() {
    let dir = TempDir::new();
    let path = copy_fixture(&dir, "tone-a.flac");
    for (value, expected) in [
        ("2019", Some(2019)),
        ("2019-05-01", Some(2019)),
        ("garbage", None),
    ] {
        rewrite(&path, |tag| insert(tag, ItemKey::RecordingDate, value));
        let tags = read_tags(&path).expect("read the retagged FLAC");
        assert_eq!(tags.year, expected, "{value:?}");
    }
}

#[test]
fn explicit_has_three_states_from_mp4_rtng() {
    let dir = TempDir::new();
    let path = copy_fixture(&dir, "tone-a-aac.m4a");
    for (value, expected) in [
        (Some("1"), Some(true)),
        (Some("4"), Some(true)),
        (Some("2"), Some(false)),
        (Some("0"), Some(false)),
        (Some("7"), None),
        (None, None),
    ] {
        rewrite(&path, |tag| {
            insert(tag, ItemKey::TrackTitle, "Advisory");
            if let Some(value) = value {
                insert(tag, ItemKey::ParentalAdvisory, value);
            }
        });
        let tags = read_tags(&path).expect("read the retagged M4A");
        assert_eq!(tags.explicit, expected, "{value:?}");
    }
}

#[test]
fn explicit_reads_itunesadvisory_from_id3v2() {
    let dir = TempDir::new();
    let path = copy_fixture(&dir, "tone-a.mp3");
    for (value, expected) in [
        (Some("1"), Some(true)),
        (Some("2"), Some(false)),
        (None, None),
    ] {
        rewrite(&path, |tag| {
            if let Some(value) = value {
                insert(tag, ItemKey::ParentalAdvisory, value);
            }
        });
        let tags = read_tags(&path).expect("read the retagged MP3");
        assert_eq!(tags.explicit, expected, "{value:?}");
    }
}

#[test]
fn explicit_reads_itunesadvisory_from_flac_and_ogg() {
    for name in ["tone-a.flac", "tone-a.ogg"] {
        for (value, key) in [
            (Some("1"), "itunesadvisory"),
            (Some("2"), "ItUnEsAdViSoRy"),
            (None, "ITUNESADVISORY"),
        ] {
            let dir = TempDir::new();
            let path = copy_fixture(&dir, name);
            set_advisory(&path, key, value);
            let tags = read_tags(&path).unwrap_or_else(|err| panic!("{name}: {err}"));
            let expected = value.map(|value| value == "1");
            assert_eq!(tags.explicit, expected, "{name} {value:?}");
        }
    }
}

/// One Vorbis position case: the comments to write, the expected track pair
/// and the expected disc pair.
type PositionCase = (
    &'static [(&'static str, &'static str)],
    (Option<u32>, Option<u32>),
    (Option<u32>, Option<u32>),
);

#[test]
fn vorbis_number_fields_split_on_slash_and_explicit_totals_win() {
    for name in ["tone-a.flac", "tone-a.ogg"] {
        let cases: &[PositionCase] = &[
            (
                &[("TRACKNUMBER", "3/12")],
                (Some(3), Some(12)),
                (None, None),
            ),
            (
                &[("TRACKTOTAL", "99"), ("TRACKNUMBER", "3/12")],
                (Some(3), Some(99)),
                (None, None),
            ),
            (
                &[("TRACKNUMBER", "3/12"), ("TRACKTOTAL", "99")],
                (Some(3), Some(99)),
                (None, None),
            ),
            (&[("TRACKNUMBER", "03")], (Some(3), None), (None, None)),
            (&[("TRACKNUMBER", "A1")], (None, None), (None, None)),
            (&[("DISCNUMBER", "1/2")], (None, None), (Some(1), Some(2))),
            (
                &[("DISCNUMBER", "1/2"), ("DISCTOTAL", "9")],
                (None, None),
                (Some(1), Some(9)),
            ),
        ];
        for (pairs, track, disc) in cases {
            let dir = TempDir::new();
            let path = copy_fixture(&dir, name);
            set_positions(&path, pairs);
            let tags = read_tags(&path).unwrap_or_else(|err| panic!("{name}: {err}"));
            assert_eq!(
                (tags.track_number, tags.track_total),
                *track,
                "{name} {pairs:?}"
            );
            assert_eq!(
                (tags.disc_number, tags.disc_total),
                *disc,
                "{name} {pairs:?}"
            );
        }
    }
}

#[test]
fn reading_tags_and_cover_matches_the_separate_calls() {
    let dir = TempDir::new();
    let path = copy_fixture(&dir, "tone-a.flac");
    rewrite(&path, |tag| write_all_fields(tag, false));
    set_advisory(&path, "ITUNESADVISORY", Some("1"));

    let (combined_tags, combined_cover) =
        read_tags_and_cover(&path).expect("read tags and cover together");
    assert_eq!(combined_tags, read_tags(&path).expect("read tags"));
    assert_eq!(
        combined_cover,
        embedded_front_cover(&path).expect("read the cover")
    );
    assert!(combined_cover.is_some(), "the fixture copy has a cover");
}

#[test]
fn compilation_flag_and_various_artists() {
    let dir = TempDir::new();
    let path = copy_fixture(&dir, "tone-a.flac");
    for (value, expected) in [("1", true), ("0", false), ("garbage", false)] {
        rewrite(&path, |tag| insert(tag, ItemKey::FlagCompilation, value));
        let tags = read_tags(&path).expect("read the retagged FLAC");
        assert_eq!(tags.compilation, expected, "{value:?}");
        assert_eq!(tags.is_compilation(), expected, "{value:?}");
    }

    rewrite(&path, |tag| {
        insert(tag, ItemKey::AlbumArtist, "Various Artists");
    });
    let tags = read_tags(&path).expect("read the retagged FLAC");
    assert!(!tags.compilation);
    assert!(tags.is_compilation());
    assert!(is_compilation(false, Some("  various   artists ")));
    assert!(is_compilation(true, None));
    assert!(!is_compilation(false, Some("Various Artist")));
    assert!(!is_compilation(false, None));
}

#[test]
fn album_keys_normalize_case_and_whitespace() {
    let left = album_key(Some("  Test   Artist "), "Test   Album", "ignored").unwrap();
    let right = album_key(Some("test artist"), "  TEST ALBUM  ", "other").unwrap();
    assert_eq!(left, right);
    assert_eq!(album_ref(&left), album_ref(&right));

    let reference = album_ref(&left);
    assert_eq!(reference.source(), "local");
    assert!(reference.id().starts_with('b'));
    assert_eq!(reference.id().len(), 27);
}

#[test]
fn album_keys_keep_album_artists_apart() {
    let first = album_key(Some("Artist One"), "Same Album", "folder").unwrap();
    let second = album_key(Some("Artist Two"), "Same Album", "folder").unwrap();
    assert_ne!(first, second);
    assert_ne!(album_ref(&first), album_ref(&second));
}

#[test]
fn album_keys_fall_back_to_the_folder_without_an_album_artist() {
    let first = album_key(None, "Same Album", "folder-a").unwrap();
    let same = album_key(None, "  same   ALBUM ", "folder-a").unwrap();
    let other_folder = album_key(None, "Same Album", "folder-b").unwrap();
    let other_case = album_key(None, "Same Album", "Folder-A").unwrap();

    assert_eq!(first, same);
    assert_eq!(album_ref(&first), album_ref(&same));
    assert_ne!(album_ref(&first), album_ref(&other_folder));
    assert_ne!(
        album_ref(&first),
        album_ref(&other_case),
        "the caller's folder key is used as given"
    );
    assert!(matches!(first, AlbumKey::Folder { .. }));
}

#[test]
fn album_keys_need_an_album_title() {
    assert_eq!(album_key(Some("Artist"), "", "folder"), None);
    assert_eq!(album_key(Some("Artist"), "   ", "folder"), None);
    assert_eq!(album_key(None, "", "folder"), None);
    assert_eq!(
        album_key(Some("   "), "Title", "folder"),
        Some(AlbumKey::Folder {
            folder_key: "folder".to_owned(),
            title: "title".to_owned()
        }),
        "an empty album artist means no album artist"
    );
}

#[test]
fn musicbrainz_ids_win_over_names() {
    let named = artist_key("AC/DC", None).unwrap();
    let identified = artist_key("AC/DC", Some(MBID_ARTIST)).unwrap();
    assert_ne!(named, identified);
    assert_ne!(artist_ref(&named), artist_ref(&identified));

    let same_id = artist_key("Another Name", Some(&MBID_ARTIST.to_ascii_uppercase())).unwrap();
    assert_eq!(identified, same_id);
    assert_eq!(artist_ref(&identified), artist_ref(&same_id));
    assert_eq!(artist_ref(&identified).source(), "local");
    assert!(artist_ref(&identified).id().starts_with('r'));
    assert_eq!(artist_ref(&identified).id().len(), 27);

    assert!(matches!(identified, ArtistKey::MusicBrainz { .. }));
    assert!(matches!(named, ArtistKey::Name { .. }));
    assert_eq!(artist_key("   ", None), None);
    assert!(artist_key("", Some(MBID_ARTIST)).is_some());
}

#[test]
fn artist_mbids_pair_only_when_the_counts_match() {
    let dir = TempDir::new();
    let path = copy_fixture(&dir, "tone-a.flac");
    rewrite(&path, |tag| {
        add(tag, ItemKey::TrackArtist, "Artist One");
        add(tag, ItemKey::TrackArtist, "Artist Two");
        insert(tag, ItemKey::MusicBrainzArtistId, MBID_ARTIST);
    });
    let tags = read_tags(&path).expect("read the retagged FLAC");
    assert_eq!(tags.musicbrainz_artist_ids, vec![MBID_ARTIST.to_owned()]);
    assert_eq!(
        tags.artist_mbid(0),
        None,
        "one id for two artists is ambiguous"
    );
    assert_eq!(tags.artist_refs().len(), 2);
}

#[test]
fn pinned_ids_are_stable_across_runs() {
    let album = album_key(Some("OxiTide"), "Foundations", "C:/music").unwrap();
    assert_eq!(
        album_ref(&album).as_str(),
        "local:bg5ypi6s2aequglljh3fxk4cz2e"
    );
    let artist = artist_key("OxiTide", None).unwrap();
    assert_eq!(
        artist_ref(&artist).as_str(),
        "local:rh6gklcymflzz32ut2w2emz3wte"
    );
    let unicode_album = album_key(Some("Caf\u{e9}"), "Caf\u{e9}", "folder").unwrap();
    assert_eq!(
        album_ref(&unicode_album).as_str(),
        "local:beh2xjbp2eox3jkpct7qpdzvzjq"
    );
}

#[test]
fn unicode_normalisation_forms_share_keys() {
    let nfc = "Caf\u{e9}";
    let nfd = "Cafe\u{301}";
    assert_eq!(normalize_name(nfc), normalize_name(nfd));

    let nfc_album = album_key(Some(nfc), nfc, "folder").unwrap();
    let nfd_album = album_key(Some(nfd), nfd, "folder").unwrap();
    assert_eq!(
        album_ref(&nfc_album),
        album_ref(&nfd_album),
        "NFC and NFD spellings of the same name are one album"
    );

    let nfc_artist = artist_key(nfc, None).unwrap();
    let nfd_artist = artist_key(nfd, None).unwrap();
    assert_eq!(
        artist_ref(&nfc_artist),
        artist_ref(&nfd_artist),
        "NFC and NFD spellings of the same name are one artist"
    );
}

#[test]
fn normalize_name_is_idempotent() {
    let hangul_nfd = "\u{1112}\u{1161}\u{11ab}\u{1100}\u{116e}\u{11a8}";
    for name in [
        "\u{130}stanbul",
        "\u{1c5}",
        hangul_nfd,
        "Caf\u{e9}",
        "  A   B  ",
    ] {
        let once = normalize_name(name);
        assert_eq!(normalize_name(&once), once, "{name:?}");
    }
}

#[test]
fn a_file_without_tags_is_ok_with_empty_fields() {
    let dir = TempDir::new();
    let path = copy_fixture(&dir, "tone-a.flac");
    TagType::VorbisComments
        .remove_from_path(&path, WriteOptions::default())
        .expect("remove the FLAC tag");

    let tags = read_tags(&path).expect("read an untagged FLAC");
    assert_eq!(tags.title, None);
    assert_eq!(tags.artist, None);
    assert!(tags.artists.is_empty());
    assert_eq!(tags.album, None);
    assert_eq!(tags.album_artist, None);
    assert_eq!(tags.track_number, None);
    assert_eq!(tags.track_total, None);
    assert_eq!(tags.disc_number, None);
    assert_eq!(tags.disc_total, None);
    assert_eq!(tags.year, None);
    assert!(tags.genres.is_empty());
    assert_eq!(tags.replay_gain, ReplayGain::default());
    assert_eq!(tags.explicit, None);
    assert!(!tags.has_lyrics);
    assert!(!tags.compilation);
    assert!(tags.musicbrainz_artist_ids.is_empty());
    assert_eq!(tags.musicbrainz_album_artist_id, None);
    assert!(!tags.has_front_cover);
    assert_eq!(tags.format.codec.as_deref(), Some("flac"));
    assert_eq!(tags.format.sample_rate, Some(8_000));
}

#[test]
fn a_non_audio_file_is_an_error() {
    let dir = TempDir::new();
    let path = dir.path().join("notes.mp3");
    fs::write(&path, b"this is not audio\n").expect("write the text file");
    assert!(
        matches!(read_tags(&path), Err(TagError::Parse(_))),
        "a text file must not read as empty tags"
    );
}

#[test]
fn folder_cover_priority_and_case() {
    let dir = TempDir::new();
    let album = dir.path().join("album");
    fs::create_dir_all(&album).expect("create the album folder");
    assert_eq!(folder_cover(&album), None);

    let folder = album.join("folder.PNG");
    fs::write(&folder, b"png").expect("write folder.png");
    assert_eq!(folder_cover(&album), Some(folder));

    let front = album.join("FRONT.JpEg");
    fs::write(&front, b"jpeg").expect("write FRONT.JpEg");
    assert_eq!(
        folder_cover(&album),
        Some(album.join("folder.PNG")),
        "folder beats front"
    );

    let cover_jpg = album.join("Cover.JPG");
    fs::write(&cover_jpg, b"jpg").expect("write Cover.JPG");
    assert_eq!(
        folder_cover(&album),
        Some(cover_jpg),
        "cover beats folder; .jpg beats .png"
    );

    let cover_png = album.join("cover.PNG");
    fs::write(&cover_png, b"png").expect("write cover.PNG");
    assert_eq!(
        folder_cover(&album),
        Some(album.join("Cover.JPG")),
        "jpg beats png"
    );

    let only_directory = dir.path().join("only-directory");
    fs::create_dir_all(only_directory.join("cover.jpg"))
        .expect("create a directory named cover.jpg");
    assert_eq!(folder_cover(&only_directory), None);
}

#[test]
fn embedded_cover_is_the_front_cover_then_the_first_picture() {
    let dir = TempDir::new();
    let path = copy_fixture(&dir, "tone-a.flac");
    assert_eq!(embedded_front_cover(&path).expect("read no cover"), None);

    rewrite(&path, |tag| {
        tag.push_picture(picture(PictureType::CoverBack, b"back"));
        tag.push_picture(picture(PictureType::CoverFront, COVER_PNG));
    });
    let cover = embedded_front_cover(&path)
        .expect("read the cover")
        .expect("a cover is present");
    assert_eq!(cover.mime, "image/png");
    assert_eq!(cover.data, COVER_PNG);
    assert!(
        read_tags(&path)
            .expect("read the retagged FLAC")
            .has_front_cover
    );

    rewrite(&path, |tag| {
        tag.push_picture(picture(PictureType::Other, b"other"));
    });
    let cover = embedded_front_cover(&path)
        .expect("read the fallback")
        .expect("the first picture is the fallback");
    assert_eq!(cover.data, b"other");
}

#[test]
fn art_ref_is_a_content_hash() {
    let first = art_ref(COVER_PNG);
    assert_eq!(first, art_ref(COVER_PNG));
    assert_eq!(first.source(), "local");
    assert!(first.id().starts_with('a'));
    assert_eq!(first.id().len(), 27);
    assert_ne!(first, art_ref(b"other bytes"));
}
