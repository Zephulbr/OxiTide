//! A file's own lyrics (V2-D13): the text a tagger embedded, read when one is
//! asked for, never by the scan (the index keeps only the `has_lyrics` flag).
//!
//! Where the text lives: ID3v2 `USLT` (and `SYLT`, the synchronised frame, as
//! timed lines), Vorbis `LYRICS` and `UNSYNCEDLYRICS`, MP4 `©lyr`. The answer is
//! one text. A timed `SYLT` is written out as LRC lines (`[mm:ss.xx]text`), so
//! the caller parses one format whatever the container; a plain text stays as
//! the tagger wrote it, and so does a `USLT` that already holds LRC lines.
//!
//! Blocking: it opens and parses the file. Callers run it on a blocking pool.
//! Nothing here logs or returns a tag's text in an error.

use std::fmt;
use std::fs::File;
use std::path::Path;

use lofty::config::ParseOptions;
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::id3::v2::{Frame, FrameId, SyncTextContentType, SynchronizedTextFrame, TimestampFormat};
use lofty::mpeg::MpegFile;
use lofty::tag::ItemKey;

/// The longest lyrics text read, in bytes. A tag holding more is cut at a
/// character boundary; lyrics are kilobytes, and a tag is untrusted input.
pub const MAX_LYRICS_BYTES: usize = 256 * 1024;

/// Why a file's lyrics could not be read. No variant carries a tag value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LyricsError {
    /// The file could not be opened.
    Unreadable,
    /// The file is not audio this reader understands.
    Format,
}

impl fmt::Display for LyricsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            LyricsError::Unreadable => "the file could not be opened",
            LyricsError::Format => "the file is not audio this reader understands",
        })
    }
}

impl std::error::Error for LyricsError {}

/// The embedded lyrics of the audio file at `path`: a timed `SYLT` as LRC, else
/// the first non-empty `USLT` / `LYRICS` / `UNSYNCEDLYRICS` / `©lyr` text.
/// `Ok(None)` is a readable file with no lyrics.
pub fn read_embedded_lyrics(path: &Path) -> Result<Option<String>, LyricsError> {
    let (tagged, synced) = open(path)?;
    if let Some(lrc) = synced {
        return Ok(Some(lrc));
    }
    for key in [ItemKey::Lyrics, ItemKey::UnsyncLyrics] {
        for tag in tagged.tags() {
            for text in tag.get_strings(key) {
                if !text.trim().is_empty() {
                    return Ok(Some(clip(text)));
                }
            }
        }
    }
    Ok(None)
}

fn open(path: &Path) -> Result<(TaggedFile, Option<String>), LyricsError> {
    let probe = lofty::probe::Probe::open(path)
        .map_err(|_| LyricsError::Unreadable)?
        .guess_file_type()
        .map_err(|_| LyricsError::Unreadable)?;
    if probe.file_type() == Some(FileType::Mpeg) {
        // MP3: the timed frame is not in the generic tag, so read the ID3v2 tag itself.
        let mut file = File::open(path).map_err(|_| LyricsError::Unreadable)?;
        let mpeg =
            MpegFile::read_from(&mut file, ParseOptions::new()).map_err(|_| LyricsError::Format)?;
        let synced = mpeg.id3v2().and_then(synced_lyrics);
        return Ok((mpeg.into(), synced));
    }
    let tagged = probe.read().map_err(|_| LyricsError::Format)?;
    Ok((tagged, None))
}

/// The first `SYLT` frame that is lyrics in milliseconds, as LRC lines.
fn synced_lyrics(tag: &lofty::id3::v2::Id3v2Tag) -> Option<String> {
    let wanted = FrameId::Valid("SYLT".into());
    for frame in tag {
        let Frame::Binary(binary) = frame else {
            continue;
        };
        if *frame.id() != wanted {
            continue;
        }
        let Ok(timed) = SynchronizedTextFrame::parse(&binary.data, frame.flags()) else {
            continue;
        };
        if timed.content_type != SyncTextContentType::Lyrics
            || timed.timestamp_format != TimestampFormat::MS
        {
            continue;
        }
        let lrc = to_lrc(&timed.content);
        if !lrc.trim().is_empty() {
            return Some(lrc);
        }
    }
    None
}

/// `[mm:ss.xx]text` lines, one per timed text, in time order.
fn to_lrc(content: &[(u32, String)]) -> String {
    let mut lines: Vec<&(u32, String)> = content.iter().collect();
    lines.sort_by_key(|(time, _)| *time);
    let mut out = String::new();
    for (time, text) in lines {
        let text = text.trim_matches(['\r', '\n']).trim();
        let centis = time / 10;
        out.push_str(&format!(
            "[{:02}:{:02}.{:02}]{text}\n",
            centis / 6000,
            centis / 100 % 60,
            centis % 100
        ));
        if out.len() >= MAX_LYRICS_BYTES {
            break;
        }
    }
    clip(&out)
}

fn clip(text: &str) -> String {
    if text.len() <= MAX_LYRICS_BYTES {
        return text.to_owned();
    }
    let mut end = MAX_LYRICS_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timed_texts_become_lrc_lines_in_time_order() {
        let lrc = to_lrc(&[
            (61_230, "second".to_owned()),
            (1_500, " first\r\n".to_owned()),
            (3_600_000, "past the hour".to_owned()),
        ]);
        assert_eq!(
            lrc,
            "[00:01.50]first\n[01:01.23]second\n[60:00.00]past the hour\n"
        );
    }

    #[test]
    fn clipping_cuts_at_a_character_boundary() {
        let long = "é".repeat(MAX_LYRICS_BYTES);
        let clipped = clip(&long);
        assert!(clipped.len() <= MAX_LYRICS_BYTES);
        assert!(clipped.chars().all(|c| c == 'é'));
        assert_eq!(clip("short"), "short");
    }

    #[test]
    fn a_missing_file_is_unreadable_and_names_no_text() {
        let error = read_embedded_lyrics(Path::new("no-such-file.flac")).unwrap_err();
        assert_eq!(error, LyricsError::Unreadable);
        assert!(!error.to_string().contains("no-such-file"));
    }
}
