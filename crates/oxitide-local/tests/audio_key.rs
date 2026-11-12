//! V2-D32: a local file's audio key must survive every edit that only
//! rewrites tag metadata, and change when the audio does. This is the gate the
//! scanner plan waits on.

use std::fs;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use lofty::config::WriteOptions;
use lofty::file::TaggedFileExt;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::Accessor;
use lofty::tag::{Tag, TagExt, TagType};
use oxitide_local::audio_key::{audio_key, audio_key_from_source, AudioKey, AudioKeyError};
use symphonia::core::io::MediaSource;

const FIXTURE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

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
            "oxitide-audio-key-{}-{}",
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

/// The whole V2-D32 check for one format: a tag-only rewrite (fields, a large
/// comment, artwork added and removed) and a move/rename keep the key, while
/// the second tone's file has another key.
fn check_format(name: &str, other: &str, method: char) {
    let dir = TempDir::new();
    let path = dir.path().join(name);
    fs::copy(fixture(name), &path).expect("copy the fixture");

    let original = audio_key(&path).expect("key of the fixture");
    assert_eq!(original.method(), method, "{name}: wrong key method");

    let title = format!("{name}, retitled");
    rewrite_tags(&path, |tag| {
        tag.set_title(title.clone());
        tag.set_artist("Another Artist".to_string());
        tag.set_album("Another Album".to_string());
        tag.set_comment("grows the tag block ".repeat(256));
    });
    // The rewrite must really have happened, or the key check below proves
    // nothing.
    let tag = read_tag(&path);
    assert_eq!(tag.title().as_deref(), Some(title.as_str()), "{name}");
    assert!(
        tag.comment().is_some_and(|comment| comment.len() > 4096),
        "{name}: the large comment was not written"
    );
    assert_eq!(
        audio_key(&path).expect("key after the tag rewrite"),
        original,
        "{name}: changing the tags changed the key"
    );

    rewrite_tags(&path, |tag| tag.push_picture(cover()));
    assert_eq!(
        read_tag(&path).pictures().len(),
        1,
        "{name}: artwork not added"
    );
    assert_eq!(
        audio_key(&path).expect("key after adding artwork"),
        original,
        "{name}: adding embedded artwork changed the key"
    );

    rewrite_tags(&path, |tag| {
        // MP4's `covr` atom has no picture type, so a re-read reports `Other`;
        // remove by position rather than by type.
        while !tag.pictures().is_empty() {
            tag.remove_picture(0);
        }
    });
    assert_eq!(
        read_tag(&path).pictures().len(),
        0,
        "{name}: artwork not removed"
    );
    assert_eq!(
        audio_key(&path).expect("key after removing artwork"),
        original,
        "{name}: removing embedded artwork changed the key"
    );

    let moved = dir.path().join("somewhere else").join("renamed.bin");
    fs::create_dir_all(moved.parent().expect("move target parent"))
        .expect("create the move target");
    fs::rename(&path, &moved).expect("move the fixture");
    assert_eq!(
        audio_key(&moved).expect("key after the move"),
        original,
        "{name}: moving and renaming the file changed the key"
    );

    let other = audio_key(&fixture(other)).expect("key of the second tone");
    assert_ne!(other, original, "{name}: two different tones share a key");
}

/// Reads the primary tag back, so a no-op rewrite cannot pass unnoticed.
fn read_tag(path: &Path) -> Tag {
    lofty::read_from_path(path)
        .expect("lofty reads the fixture back")
        .primary_tag()
        .cloned()
        .expect("the primary tag is present")
}

/// A `lofty` tag-only rewrite: the file itself is never touched by hand.
fn rewrite_tags(path: &Path, change: impl FnOnce(&mut Tag)) {
    let file = lofty::read_from_path(path).expect("lofty reads the fixture");
    let tag_type = file.primary_tag_type();
    let mut tag = file
        .primary_tag()
        .cloned()
        .unwrap_or_else(|| Tag::new(tag_type));
    change(&mut tag);
    tag.save_to_path(path, WriteOptions::default())
        .expect("lofty writes the tag");
}

/// A 1x1 transparent PNG; only its presence in the tag block matters here.
fn cover() -> Picture {
    const PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];
    Picture::unchecked(PNG.to_vec())
        .pic_type(PictureType::CoverFront)
        .mime_type(MimeType::Png)
        .build()
}

#[test]
fn flac_key_survives_tag_rewrites() {
    check_format("tone-a.flac", "tone-b.flac", 'f');
}

#[test]
fn mp3_key_survives_tag_rewrites() {
    check_format("tone-a.mp3", "tone-b.mp3", 'p');
}

#[test]
fn aac_key_survives_tag_rewrites() {
    check_format("tone-a-aac.m4a", "tone-b-aac.m4a", 'p');
}

#[test]
fn alac_key_survives_tag_rewrites() {
    check_format("tone-a-alac.m4a", "tone-b-alac.m4a", 'p');
}

#[test]
fn wav_key_survives_tag_rewrites() {
    check_format("tone-a.wav", "tone-b.wav", 'p');
}

#[test]
fn aiff_key_survives_tag_rewrites() {
    check_format("tone-a.aiff", "tone-b.aiff", 'p');
}

#[test]
fn ogg_vorbis_key_survives_tag_rewrites() {
    check_format("tone-a.ogg", "tone-b.ogg", 'p');
}

/// Writes one specific tag type, leaving the file's other tags in place.
fn write_tag_type(path: &Path, tag_type: TagType, change: impl FnOnce(&mut Tag)) {
    let file = lofty::read_from_path(path).expect("lofty reads the fixture");
    let mut tag = file
        .tag(tag_type)
        .cloned()
        .unwrap_or_else(|| Tag::new(tag_type));
    change(&mut tag);
    tag.save_to_path(path, WriteOptions::default())
        .unwrap_or_else(|err| panic!("lofty writes the {tag_type:?} tag: {err}"));
}

fn read_tag_type(path: &Path, tag_type: TagType) -> Option<Tag> {
    lofty::read_from_path(path)
        .expect("lofty reads the fixture")
        .tag(tag_type)
        .cloned()
}

/// The trailing-tag cases must keep the packets method: a demuxer that trips
/// over the tag bytes would push real-world MP3s into the `Meta` fallback.
fn packets_key(path: &Path) -> AudioKey {
    match audio_key(path) {
        Ok(key @ AudioKey::Packets(_)) => key,
        other => panic!("expected a Packets key, got {other:?}"),
    }
}

#[test]
fn mp3_id3v1_tag_does_not_reach_the_key() {
    let dir = TempDir::new();
    let path = dir.path().join("tone-a.mp3");
    fs::copy(fixture("tone-a.mp3"), &path).expect("copy the fixture");
    let original = packets_key(&path);
    let size = fs::metadata(&path).expect("fixture metadata").len();

    write_tag_type(&path, TagType::Id3v1, |tag| {
        tag.set_title("ID3v1 title".to_string());
        tag.set_artist("ID3v1 artist".to_string());
        tag.set_album("ID3v1 album".to_string());
    });
    assert!(read_tag_type(&path, TagType::Id3v1).is_some());
    let bytes = fs::read(&path).expect("read the tagged MP3");
    assert_eq!(&bytes[bytes.len() - 128..bytes.len() - 125], b"TAG");
    assert_eq!(
        fs::metadata(&path).expect("fixture metadata").len(),
        size + 128,
        "an ID3v1 tag is exactly 128 bytes"
    );
    assert_eq!(packets_key(&path), original, "adding ID3v1 changed the key");

    // Rewriting changes the trailing 128 bytes, not the audio.
    write_tag_type(&path, TagType::Id3v1, |tag| {
        tag.set_title("A rewritten ID3v1 title".to_string());
        tag.set_artist("Another artist".to_string());
    });
    assert_eq!(
        packets_key(&path),
        original,
        "rewriting ID3v1 changed the key"
    );
}

#[test]
fn mp3_ape_tag_does_not_reach_the_key() {
    let dir = TempDir::new();
    let path = dir.path().join("tone-a.mp3");
    fs::copy(fixture("tone-a.mp3"), &path).expect("copy the fixture");
    let original = packets_key(&path);
    let size = fs::metadata(&path).expect("fixture metadata").len();

    write_tag_type(&path, TagType::Ape, |tag| {
        tag.set_title("APE title".to_string());
        tag.set_artist("APE artist".to_string());
        tag.set_comment("grows the trailing APE tag ".repeat(128));
    });
    assert!(read_tag_type(&path, TagType::Ape).is_some());
    let bytes = fs::read(&path).expect("read the tagged MP3");
    assert!(bytes.windows(8).any(|window| window == b"APETAGEX"));
    assert!(fs::metadata(&path).expect("fixture metadata").len() > size);
    assert_eq!(packets_key(&path), original, "adding APE changed the key");

    // A larger rewrite grows the trailing block again.
    write_tag_type(&path, TagType::Ape, |tag| {
        tag.set_comment("grows the trailing APE tag again ".repeat(256));
    });
    assert_eq!(
        packets_key(&path),
        original,
        "rewriting APE changed the key"
    );
}

#[test]
fn mp3_with_id3v2_id3v1_and_ape_keeps_the_key() {
    let dir = TempDir::new();
    let path = dir.path().join("tone-a.mp3");
    fs::copy(fixture("tone-a.mp3"), &path).expect("copy the fixture");
    let original = packets_key(&path);

    write_tag_type(&path, TagType::Id3v1, |tag| {
        tag.set_title("ID3v1 title".to_string());
    });
    write_tag_type(&path, TagType::Ape, |tag| {
        tag.set_comment("the APE tag ".repeat(256));
    });

    let file = lofty::read_from_path(&path).expect("lofty reads the tagged MP3");
    assert!(file.tag(TagType::Id3v2).is_some(), "the ID3v2 tag is gone");
    assert!(file.tag(TagType::Id3v1).is_some(), "the ID3v1 tag is gone");
    assert!(file.tag(TagType::Ape).is_some(), "the APE tag is gone");
    assert_eq!(
        packets_key(&path),
        original,
        "the tag combination changed the key"
    );

    // A primary-tag rewrite with both trailing tags present must also leave
    // the key alone.
    rewrite_tags(&path, |tag| {
        tag.set_title("rewritten with trailing tags".to_string());
    });
    assert_eq!(
        packets_key(&path),
        original,
        "rewriting ID3v2 beside ID3v1 and APE changed the key"
    );
}

#[test]
fn wav_riff_info_beside_id3v2_keeps_the_key() {
    let dir = TempDir::new();
    let path = dir.path().join("tone-a.wav");
    fs::copy(fixture("tone-a.wav"), &path).expect("copy the fixture");
    rewrite_tags(&path, |tag| tag.set_title("ID3v2 first".to_string()));

    // Start without the RIFF INFO chunk ffmpeg writes, so the test covers
    // adding it and not only rewriting it.
    let with_info = packets_key(&path);
    TagType::RiffInfo
        .remove_from_path(&path, WriteOptions::default())
        .expect("remove the RIFF INFO tag");
    assert!(read_tag_type(&path, TagType::RiffInfo).is_none());
    let original = packets_key(&path);
    assert_eq!(original, with_info, "removing RIFF INFO changed the key");

    write_tag_type(&path, TagType::RiffInfo, |tag| {
        tag.set_title("RIFF INFO title".to_string());
        tag.set_artist("RIFF INFO artist".to_string());
        tag.set_album("RIFF INFO album".to_string());
    });
    let file = lofty::read_from_path(&path).expect("lofty reads the tagged WAV");
    assert!(file.tag(TagType::Id3v2).is_some(), "the ID3v2 tag is gone");
    assert!(
        file.tag(TagType::RiffInfo).is_some(),
        "the RIFF INFO tag is missing"
    );
    assert_eq!(
        packets_key(&path),
        original,
        "adding RIFF INFO changed the key"
    );

    // Grow the INFO chunk: the LIST chunk moves, the data chunk does not.
    write_tag_type(&path, TagType::RiffInfo, |tag| {
        tag.set_title("a longer RIFF INFO title than before".to_string());
    });
    assert_eq!(
        packets_key(&path),
        original,
        "rewriting RIFF INFO changed the key"
    );
}

#[test]
fn aiff_text_chunks_beside_id3v2_keep_the_key() {
    let dir = TempDir::new();
    let path = dir.path().join("tone-a.aiff");
    fs::copy(fixture("tone-a.aiff"), &path).expect("copy the fixture");
    rewrite_tags(&path, |tag| tag.set_title("ID3v2 first".to_string()));

    let with_text = packets_key(&path);
    TagType::AiffText
        .remove_from_path(&path, WriteOptions::default())
        .expect("remove the AIFF text chunks");
    assert!(read_tag_type(&path, TagType::AiffText).is_none());
    let original = packets_key(&path);
    assert_eq!(
        original, with_text,
        "removing AIFF text chunks changed the key"
    );

    write_tag_type(&path, TagType::AiffText, |tag| {
        tag.set_title("AIFF text title".to_string());
        tag.set_artist("AIFF text artist".to_string());
    });
    let file = lofty::read_from_path(&path).expect("lofty reads the tagged AIFF");
    assert!(file.tag(TagType::Id3v2).is_some(), "the ID3v2 tag is gone");
    assert!(
        file.tag(TagType::AiffText).is_some(),
        "the AIFF text chunks are missing"
    );
    assert_eq!(
        packets_key(&path),
        original,
        "adding AIFF text chunks changed the key"
    );

    write_tag_type(&path, TagType::AiffText, |tag| {
        tag.set_title("a longer AIFF text title than before".to_string());
    });
    assert_eq!(
        packets_key(&path),
        original,
        "rewriting the AIFF text chunks changed the key"
    );
}

#[test]
fn flac_key_is_the_streaminfo_md5() {
    // tone-a.flac's STREAMINFO MD5 is b49cc2dbd8378e6e40f96d649fc3fa22;
    // the id must be its base32 form (RFC 4648, lowercase, unpadded).
    let key = audio_key(&fixture("tone-a.flac")).expect("key of the FLAC fixture");
    assert_eq!(
        key,
        AudioKey::FlacMd5([
            0xb4, 0x9c, 0xc2, 0xdb, 0xd8, 0x37, 0x8e, 0x6e, 0x40, 0xf9, 0x6d, 0x64, 0x9f, 0xc3,
            0xfa, 0x22
        ])
    );
    assert_eq!(key.id(), "fwsomfw6yg6hg4qhznvsj7q72ei");
}

/// Counts every byte the key computation pulls from the source.
struct CountingSource {
    inner: Cursor<Vec<u8>>,
    read: Arc<AtomicU64>,
}

impl Read for CountingSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.read.fetch_add(read as u64, Ordering::Relaxed);
        Ok(read)
    }
}

impl Seek for CountingSource {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

impl MediaSource for CountingSource {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.inner.get_ref().len() as u64)
    }
}

#[test]
fn flac_md5_key_reads_only_the_header() {
    let bytes = fs::read(fixture("tone-a.flac")).expect("read the FLAC fixture");
    let file_len = bytes.len() as u64;
    let read = Arc::new(AtomicU64::new(0));
    let source = CountingSource {
        inner: Cursor::new(bytes),
        read: Arc::clone(&read),
    };
    let key = audio_key_from_source(source, Some("flac")).expect("key from the source");
    assert!(matches!(key, AudioKey::FlacMd5(_)), "got {key:?}");
    assert!(
        read.load(Ordering::Relaxed) < 128,
        "FlacMd5 read {} of {file_len} bytes",
        read.load(Ordering::Relaxed)
    );
}

#[test]
fn leading_id3v2_does_not_hide_the_flac_md5() {
    let original = audio_key(&fixture("tone-a.flac")).expect("key of the FLAC fixture");
    let mut bytes = Vec::new();
    // An empty-size ID3v2.4 header (10 bytes) plus 16 bytes of padding.
    bytes.extend_from_slice(b"ID3\x04\x00\x00");
    bytes.extend_from_slice(&[0, 0, 0, 16]);
    bytes.extend_from_slice(&[0u8; 16]);
    bytes.extend_from_slice(&fs::read(fixture("tone-a.flac")).expect("read the FLAC fixture"));
    let dir = TempDir::new();
    let path = dir.path().join("id3-tagged.flac");
    fs::write(&path, bytes).expect("write the tagged FLAC");
    assert_eq!(
        audio_key(&path).expect("key with a leading ID3v2 tag"),
        original
    );
}

#[test]
fn zero_md5_flac_gets_a_packets_key() {
    let key = audio_key(&fixture("tone-a-no-md5.flac")).expect("key of the zero-MD5 FLAC");
    assert!(matches!(key, AudioKey::Packets(_)), "got {key:?}");
    // The unpatched twin takes the header path, so the zeroed MD5 field is
    // what flips the method.
    let twin = audio_key(&fixture("tone-a.flac")).expect("key of the MD5 FLAC");
    assert!(matches!(twin, AudioKey::FlacMd5(_)), "got {twin:?}");
}

#[test]
fn zero_md5_flac_key_survives_tag_rewrites() {
    check_format("tone-a-no-md5.flac", "tone-b-no-md5.flac", 'p');
}

#[test]
fn truncated_audio_reports_the_meta_fallback() {
    match audio_key(&fixture("truncated.wav")) {
        Err(AudioKeyError::Incomplete(message)) => assert!(!message.is_empty()),
        other => panic!("expected the meta fallback, got {other:?}"),
    }
}

#[test]
fn a_text_file_is_unsupported_not_a_meta_fallback() {
    let dir = TempDir::new();
    let path = dir.path().join("notes.mp3");
    fs::write(&path, b"this is not audio\n").expect("write the text file");
    assert!(
        matches!(audio_key(&path), Err(AudioKeyError::Unsupported(_))),
        "a file with no audio must not get a meta key"
    );
}

#[test]
fn reader_variant_matches_the_path_variant() {
    for name in [
        "tone-a.flac",
        "tone-a.mp3",
        "tone-a-aac.m4a",
        "tone-a-alac.m4a",
        "tone-a.wav",
        "tone-a.aiff",
        "tone-a.ogg",
    ] {
        let bytes = fs::read(fixture(name)).expect("read the fixture");
        // The extension is only a probe hint; a wrong one must not change the key.
        let from_source = audio_key_from_source(Cursor::new(bytes), Some("bin"))
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_eq!(
            from_source,
            audio_key(&fixture(name)).expect("path key"),
            "{name}"
        );
    }
}
