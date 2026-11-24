//! V2-D13: a file's embedded lyrics, read on request. Every test works on a temp
//! copy of a committed fixture, retagged with `lofty`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use lofty::config::WriteOptions;
use lofty::file::TaggedFileExt;
use lofty::id3::v2::{BinaryFrame, Frame, FrameId, Id3v2Tag};
use lofty::tag::{ItemKey, Tag, TagExt};
use oxitide_local::embedded_lyrics::{read_embedded_lyrics, LyricsError, MAX_LYRICS_BYTES};

const FIXTURE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "oxitide-lyrics-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn copy(&self, fixture: &str) -> PathBuf {
        let path = self.0.join(fixture);
        fs::copy(Path::new(FIXTURE_DIR).join(fixture), &path).unwrap();
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Replaces the primary tag with one holding only `key = text`.
fn set_text(path: &Path, key: ItemKey, text: &str) {
    let file = lofty::read_from_path(path).unwrap();
    let mut tag = Tag::new(file.primary_tag_type());
    assert!(tag.insert_text(key, text.to_owned()), "{key:?} unsupported");
    tag.save_to_path(path, WriteOptions::default()).unwrap();
}

const PLAIN: &str = "first line\nsecond line";
const LRC: &str = "[00:01.00]first line\n[00:05.50]second line";

#[test]
fn a_flac_with_vorbis_lyrics_gives_them_as_written() {
    let dir = TempDir::new();
    let flac = dir.copy("tone-a.flac");
    set_text(&flac, ItemKey::Lyrics, PLAIN);
    assert_eq!(read_embedded_lyrics(&flac).unwrap().as_deref(), Some(PLAIN));
    // LRC text stays text: the caller sees the timestamps and parses them.
    set_text(&flac, ItemKey::Lyrics, LRC);
    assert_eq!(read_embedded_lyrics(&flac).unwrap().as_deref(), Some(LRC));
    // The other Vorbis key, and an Ogg file.
    set_text(&flac, ItemKey::UnsyncLyrics, PLAIN);
    assert_eq!(read_embedded_lyrics(&flac).unwrap().as_deref(), Some(PLAIN));
    let ogg = dir.copy("tone-a.ogg");
    set_text(&ogg, ItemKey::Lyrics, PLAIN);
    assert_eq!(read_embedded_lyrics(&ogg).unwrap().as_deref(), Some(PLAIN));
}

#[test]
fn an_mp3_with_uslt_gives_plain_or_lrc_text() {
    let dir = TempDir::new();
    let mp3 = dir.copy("tone-a.mp3");
    set_text(&mp3, ItemKey::UnsyncLyrics, PLAIN);
    assert_eq!(read_embedded_lyrics(&mp3).unwrap().as_deref(), Some(PLAIN));
    set_text(&mp3, ItemKey::UnsyncLyrics, LRC);
    assert_eq!(read_embedded_lyrics(&mp3).unwrap().as_deref(), Some(LRC));
}

/// A `SYLT` body: Latin-1, `eng`, milliseconds, lyrics, no description, then each
/// text, its terminator and its 32-bit time.
fn sylt(entries: &[(&str, u32)], format: u8, content_type: u8) -> Vec<u8> {
    let mut body = vec![0, b'e', b'n', b'g', format, content_type, 0];
    for (text, time) in entries {
        body.extend_from_slice(text.as_bytes());
        body.push(0);
        body.extend_from_slice(&time.to_be_bytes());
    }
    body
}

fn write_sylt(path: &Path, body: Vec<u8>) {
    let mut tag = Id3v2Tag::new();
    tag.insert(Frame::Binary(BinaryFrame::new(
        FrameId::Valid("SYLT".into()),
        body,
    )));
    tag.save_to_path(path, WriteOptions::default()).unwrap();
}

#[test]
fn an_mp3_with_a_timed_sylt_gives_lrc_lines_in_time_order() {
    let dir = TempDir::new();
    let mp3 = dir.copy("tone-a.mp3");
    write_sylt(
        &mp3,
        sylt(&[("second line", 5_500), ("first line", 1_000)], 2, 1),
    );
    assert_eq!(
        read_embedded_lyrics(&mp3).unwrap().as_deref(),
        Some("[00:01.00]first line\n[00:05.50]second line\n")
    );
}

#[test]
fn a_sylt_that_is_not_lyrics_in_milliseconds_is_not_lyrics() {
    let dir = TempDir::new();
    let mp3 = dir.copy("tone-a.mp3");
    // MPEG-frame timestamps cannot become LRC without the sample rate, and a
    // chord track is not lyrics.
    write_sylt(&mp3, sylt(&[("la", 12)], 1, 1));
    assert_eq!(read_embedded_lyrics(&mp3).unwrap(), None);
    write_sylt(&mp3, sylt(&[("Cm", 1_000)], 2, 5));
    assert_eq!(read_embedded_lyrics(&mp3).unwrap(), None);
}

#[test]
fn an_m4a_with_lyr_gives_the_text() {
    let dir = TempDir::new();
    for fixture in ["tone-a-aac.m4a", "tone-a-alac.m4a"] {
        let m4a = dir.copy(fixture);
        set_text(&m4a, ItemKey::Lyrics, PLAIN);
        assert_eq!(
            read_embedded_lyrics(&m4a).unwrap().as_deref(),
            Some(PLAIN),
            "{fixture}"
        );
    }
}

#[test]
fn a_file_with_no_lyrics_or_an_empty_value_gives_none() {
    let dir = TempDir::new();
    for fixture in ["tone-a.flac", "tone-a.mp3", "tone-a-aac.m4a", "tone-a.ogg"] {
        let path = dir.copy(fixture);
        let file = lofty::read_from_path(&path).unwrap();
        Tag::new(file.primary_tag_type())
            .save_to_path(&path, WriteOptions::default())
            .unwrap();
        assert_eq!(read_embedded_lyrics(&path).unwrap(), None, "{fixture}");
        // ID3v2 has only the unsynchronised key (USLT); the others map `Lyrics`.
        let key = if fixture.ends_with(".mp3") {
            ItemKey::UnsyncLyrics
        } else {
            ItemKey::Lyrics
        };
        set_text(&path, key, "  \n ");
        assert_eq!(read_embedded_lyrics(&path).unwrap(), None, "{fixture}");
    }
}

#[test]
fn a_huge_value_is_cut_and_a_non_audio_file_is_a_format_error() {
    let dir = TempDir::new();
    let flac = dir.copy("tone-a.flac");
    set_text(&flac, ItemKey::Lyrics, &"la ".repeat(MAX_LYRICS_BYTES));
    let text = read_embedded_lyrics(&flac).unwrap().unwrap();
    assert!(text.len() <= MAX_LYRICS_BYTES);
    let junk = dir.0.join("not-audio.flac");
    fs::write(&junk, b"definitely not a flac").unwrap();
    assert_eq!(read_embedded_lyrics(&junk), Err(LyricsError::Format));
    assert_eq!(
        read_embedded_lyrics(&dir.0.join("gone.flac")),
        Err(LyricsError::Unreadable)
    );
}
