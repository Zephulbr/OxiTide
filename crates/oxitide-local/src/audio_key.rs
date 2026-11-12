//! The audio key: a local file's content identity (V2-D32).
//!
//! A local track id is derived from the audio itself, never from the path or
//! the tags (V2-D6), so moving a file or rewriting its tags leaves its id
//! alone. There are three methods, told apart by the first character of
//! [`AudioKey::id`]:
//!
//! - `f` — the STREAMINFO MD5 of a native FLAC file. It is an MD5 of the
//!   decoded samples, so it survives tag edits, padding changes and even a
//!   re-encode at another FLAC compression level. Read from the header only.
//! - `p` — XXH3-128 over the compressed audio packets of the default audio
//!   track, in demuxer order. Only packet payload bytes are hashed: no
//!   decoding, no timestamps, no container metadata. Packet boundaries are
//!   deliberately not hashed because for WAV and AIFF they are an artifact of
//!   the demuxer's read buffer, while for the codec formats they already
//!   shape the payload.
//! - `m` — XXH3-128 over duration, title, artist and album, for a file whose
//!   audio cannot be read to the end (V2-D32 "partly unreadable audio"). Such
//!   an id changes on a tag edit, so the tag editor must stay disabled for
//!   it; [`audio_key`] reports the fallback with [`AudioKeyError::Incomplete`]
//!   and the caller builds the key with [`AudioKey::meta`].
//!
//! # Known limits
//!
//! These are properties of the methods, not defects to fix:
//!
//! - A truncated MP3, or any stream whose container declares no length, is
//!   simply shorter audio. The demuxer stops at a frame boundary normally, so
//!   the file gets a `p` key over the frames that are present instead of a
//!   `m` fallback.
//! - A FLAC cut after an intact STREAMINFO keeps its `f` key: that method
//!   reads the header only and never notices the missing frames.
//! - FLAC inside MP4 hashes packets; `f` is only for native FLAC files.
//!
//! The scanner runs this over thousands of files: `FlacMd5` reads the file
//! header and nothing else, and `Packets` streams the packets through the
//! hasher instead of loading the file into memory.

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

use oxitide_core::TrackRef;
use symphonia::core::codecs::audio::VerificationCheck;
use symphonia::core::codecs::CodecParameters;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::well_known::FORMAT_ID_FLAC;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use xxhash_rust::xxh3::Xxh3;

/// The source key of the Local source (V2-D19): a local track ref is
/// `local:<audio key id>`.
pub const LOCAL_SOURCE_KEY: &str = "local";

/// The content identity of one local audio file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AudioKey {
    /// The STREAMINFO MD5 of a native FLAC file, read from its header.
    FlacMd5([u8; 16]),
    /// XXH3-128 over the compressed audio packets of the default audio track.
    Packets(u128),
    /// XXH3-128 over duration, title, artist and album, for audio that cannot
    /// be read to the end.
    Meta(u128),
}

impl AudioKey {
    /// The id string: one method letter and 26 lowercase base32 digits, 27
    /// characters in total.
    pub fn id(&self) -> String {
        let (method, bytes) = match self {
            AudioKey::FlacMd5(md5) => ('f', *md5),
            AudioKey::Packets(hash) => ('p', hash.to_be_bytes()),
            AudioKey::Meta(hash) => ('m', hash.to_be_bytes()),
        };
        let mut id = String::with_capacity(27);
        id.push(method);
        id.push_str(&base32_encode(&bytes));
        id
    }

    /// Parses an id produced by [`AudioKey::id`].
    pub fn from_id(id: &str) -> Result<Self, AudioKeyIdError> {
        let mut chars = id.chars();
        let method = chars.next().ok_or(AudioKeyIdError::Length)?;
        let digits = chars.as_str();
        if digits.chars().count() != 26 {
            return Err(AudioKeyIdError::Length);
        }
        let bytes = base32_decode(digits).ok_or(AudioKeyIdError::Encoding)?;
        let bytes: [u8; 16] = bytes.try_into().map_err(|_| AudioKeyIdError::Length)?;
        match method {
            'f' => Ok(AudioKey::FlacMd5(bytes)),
            'p' => Ok(AudioKey::Packets(u128::from_be_bytes(bytes))),
            'm' => Ok(AudioKey::Meta(u128::from_be_bytes(bytes))),
            other => Err(AudioKeyIdError::Method(other)),
        }
    }

    /// The method letter: `f`, `p` or `m`.
    pub fn method(&self) -> char {
        match self {
            AudioKey::FlacMd5(_) => 'f',
            AudioKey::Packets(_) => 'p',
            AudioKey::Meta(_) => 'm',
        }
    }

    /// The core track ref of this key: `local:<id>`.
    pub fn track_ref(&self) -> TrackRef {
        // The source key is a valid constant and `id()` is 27 ASCII
        // characters, so the ref is valid by construction.
        TrackRef::new(LOCAL_SOURCE_KEY, &self.id())
            .expect("the local source key and an audio key id are always a valid ref")
    }

    /// A key for a file whose audio the demuxer could not read to the end.
    ///
    /// Duration is hashed in whole milliseconds and every field is
    /// length-prefixed, so two different field splits cannot collide.
    pub fn meta(duration: Duration, title: &str, artist: &str, album: &str) -> Self {
        let millis = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
        let mut hasher = Xxh3::new();
        hasher.update(&millis.to_le_bytes());
        for field in [title, artist, album] {
            hasher.update(&(field.len() as u64).to_le_bytes());
            hasher.update(field.as_bytes());
        }
        AudioKey::Meta(hasher.digest128())
    }
}

impl fmt::Display for AudioKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.id())
    }
}

/// Why an [`AudioKey::from_id`] parse failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AudioKeyIdError {
    #[error("an audio key id is one method letter and 26 base32 digits")]
    Length,
    #[error("unknown audio key method letter '{0}'")]
    Method(char),
    #[error("an audio key id must be lowercase unpadded RFC 4648 base32")]
    Encoding,
}

/// Why [`audio_key`] could not derive a key.
#[derive(Debug, thiserror::Error)]
pub enum AudioKeyError {
    /// The file could not be opened or read at all.
    #[error("cannot read audio file: {0}")]
    Io(#[from] io::Error),
    /// No audio container or track this build can read.
    #[error("unsupported audio: {0}")]
    Unsupported(String),
    /// The audio was recognised but the demuxer could not read it to the end
    /// (damaged or truncated). The caller falls back to [`AudioKey::meta`].
    #[error("audio could not be read to the end: {0}")]
    Incomplete(String),
}

/// Derives the audio key of the file at `path`.
pub fn audio_key(path: &Path) -> Result<AudioKey, AudioKeyError> {
    let file = File::open(path)?;
    let extension = path.extension().and_then(|ext| ext.to_str());
    audio_key_from_source(file, extension)
}

/// Derives the audio key from an already open source. `extension` is only a
/// probe hint and may be `None`.
pub fn audio_key_from_source(
    mut source: impl MediaSource + 'static,
    extension: Option<&str>,
) -> Result<AudioKey, AudioKeyError> {
    if let Some(md5) = flac_streaminfo_md5(&mut source)? {
        return Ok(AudioKey::FlacMd5(md5));
    }
    source.seek(SeekFrom::Start(0))?;

    let mut hint = Hint::new();
    if let Some(extension) = extension {
        hint.with_extension(extension);
    }
    let stream = MediaSourceStream::new(Box::new(source), Default::default());
    let mut reader = symphonia::default::get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(probe_error)?;

    let (track_id, flac_md5) = {
        let track = reader
            .default_track(TrackType::Audio)
            .ok_or_else(|| AudioKeyError::Unsupported("no audio track".into()))?;
        let md5 = if reader.format_info().format == FORMAT_ID_FLAC {
            match track.codec_params.as_ref() {
                Some(CodecParameters::Audio(params)) => match params.verification_check {
                    Some(VerificationCheck::Md5(md5)) => Some(md5),
                    _ => None,
                },
                _ => None,
            }
        } else {
            None
        };
        (track.id, md5)
    };
    // A malformed FLAC may carry STREAMINFO past the first metadata block; the
    // header fast path above only looks at the first one.
    if let Some(md5) = flac_md5 {
        return Ok(AudioKey::FlacMd5(md5));
    }

    let mut hasher = Xxh3::new();
    loop {
        match reader.next_packet() {
            Ok(Some(packet)) => {
                if packet.track_id == track_id {
                    hasher.update(&packet.data);
                }
            }
            Ok(None) => return Ok(AudioKey::Packets(hasher.digest128())),
            Err(err) => return Err(read_error(err)),
        }
    }
}

/// Maps a probe failure: an unrecognised stream has no key method at all,
/// while a recognised one that fails to initialise is damaged audio.
fn probe_error(err: SymphoniaError) -> AudioKeyError {
    match err {
        SymphoniaError::Unsupported(message) => AudioKeyError::Unsupported(message.into()),
        SymphoniaError::DecodeError(message) => AudioKeyError::Incomplete(message.into()),
        other => read_error(other),
    }
}

/// Maps a read failure. Reaching the end early is damaged audio, which falls
/// back to a `Meta` key; any other I/O failure means the file could not be
/// read and must not become content identity. Other demuxer errors are treated
/// as damaged audio too.
fn read_error(err: SymphoniaError) -> AudioKeyError {
    match err {
        SymphoniaError::IoError(err) if err.kind() != io::ErrorKind::UnexpectedEof => {
            AudioKeyError::Io(err)
        }
        other => AudioKeyError::Incomplete(other.to_string()),
    }
}

const FLAC_MARKER: [u8; 4] = *b"fLaC";
const STREAMINFO_LEN: u32 = 34;
const STREAMINFO_MD5_OFFSET: usize = 18;

/// Reads the STREAMINFO MD5 from a native FLAC header without touching the
/// audio frames. Returns `None` for anything that is not a native FLAC with a
/// non-zero MD5 (a zero MD5 means "not computed" and falls back to packets).
fn flac_streaminfo_md5(source: &mut (impl Read + Seek)) -> io::Result<Option<[u8; 16]>> {
    source.seek(SeekFrom::Start(0))?;
    let Some(prefix) = read_array::<4>(source)? else {
        return Ok(None);
    };

    // A leading ID3v2 tag is legal before the FLAC marker and the probe skips
    // it too. Its size excludes the 10-byte header and any footer.
    if &prefix[..3] == b"ID3" {
        let Some(rest) = read_array::<6>(source)? else {
            return Ok(None);
        };
        // rest = revision, flags, then the four syncsafe size bytes.
        let Some(size) = syncsafe_u32(&rest[2..6]) else {
            return Ok(None);
        };
        let footer = if rest[1] & 0x10 != 0 { 10 } else { 0 };
        source.seek(SeekFrom::Start(10 + u64::from(size) + footer))?;
        let Some(marker) = read_array::<4>(source)? else {
            return Ok(None);
        };
        if marker != FLAC_MARKER {
            return Ok(None);
        }
    } else if prefix != FLAC_MARKER {
        return Ok(None);
    }

    let Some(block) = read_array::<4>(source)? else {
        return Ok(None);
    };
    let block_type = block[0] & 0x7f;
    let length = u32::from_be_bytes([0, block[1], block[2], block[3]]);
    // Strictly STREAMINFO is the first metadata block and 34 bytes long.
    if block_type != 0 || length != STREAMINFO_LEN {
        return Ok(None);
    }
    let Some(info) = read_array::<{ STREAMINFO_LEN as usize }>(source)? else {
        return Ok(None);
    };
    let mut md5 = [0u8; 16];
    md5.copy_from_slice(&info[STREAMINFO_MD5_OFFSET..]);
    if md5 == [0; 16] {
        return Ok(None);
    }
    Ok(Some(md5))
}

/// Reads exactly `N` bytes, or `None` when the file ends first.
fn read_array<const N: usize>(source: &mut impl Read) -> io::Result<Option<[u8; N]>> {
    let mut bytes = [0u8; N];
    match source.read_exact(&mut bytes) {
        Ok(()) => Ok(Some(bytes)),
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => Ok(None),
        Err(err) => Err(err),
    }
}

/// Decodes an ID3v2 syncsafe integer; a set high bit means a damaged tag.
fn syncsafe_u32(bytes: &[u8]) -> Option<u32> {
    let [a, b, c, d] = bytes else {
        return None;
    };
    if bytes.iter().any(|byte| byte & 0x80 != 0) {
        return None;
    }
    Some((u32::from(*a) << 21) | (u32::from(*b) << 14) | (u32::from(*c) << 7) | u32::from(*d))
}

/// Lowercase, unpadded RFC 4648 base32.
fn base32_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut out = String::with_capacity((bytes.len() * 8).div_ceil(5));
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for byte in bytes {
        buffer = (buffer << 8) | u32::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(char::from(ALPHABET[((buffer >> bits) & 0x1f) as usize]));
        }
    }
    if bits > 0 {
        out.push(char::from(
            ALPHABET[((buffer << (5 - bits)) & 0x1f) as usize],
        ));
    }
    out
}

/// Strict inverse of [`base32_encode`]: lowercase, unpadded, no stray bits.
fn base32_decode(text: &str) -> Option<Vec<u8>> {
    if matches!(text.len() % 8, 1 | 3 | 6) {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() * 5 / 8);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for byte in text.bytes() {
        let value = match byte {
            b'a'..=b'z' => byte - b'a',
            b'2'..=b'7' => byte - b'2' + 26,
            _ => return None,
        };
        buffer = (buffer << 5) | u32::from(value);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    if bits > 0 && buffer & ((1 << bits) - 1) != 0 {
        return None;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base32_matches_rfc4648_vectors() {
        let vectors = [
            ("", ""),
            ("f", "my"),
            ("fo", "mzxq"),
            ("foo", "mzxw6"),
            ("foob", "mzxw6yq"),
            ("fooba", "mzxw6ytb"),
            ("foobar", "mzxw6ytboi"),
        ];
        for (plain, encoded) in vectors {
            assert_eq!(base32_encode(plain.as_bytes()), encoded);
            assert_eq!(base32_decode(encoded).unwrap(), plain.as_bytes());
        }
    }

    #[test]
    fn id_is_a_method_letter_and_26_digits() {
        for key in [
            AudioKey::FlacMd5([0; 16]),
            AudioKey::Packets(0),
            AudioKey::Meta(0),
        ] {
            let id = key.id();
            assert_eq!(id.len(), 27);
            assert_eq!(id.chars().next(), Some(key.method()));
            assert!(id[1..]
                .chars()
                .all(|c| c.is_ascii_lowercase() || ('2'..='7').contains(&c)));
        }
        assert_eq!(
            AudioKey::FlacMd5([0; 16]).id(),
            format!("f{}", "a".repeat(26))
        );
    }

    #[test]
    fn id_round_trips() {
        for key in [
            AudioKey::FlacMd5([
                0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
                0xee, 0xff,
            ]),
            AudioKey::FlacMd5([0xff; 16]),
            AudioKey::Packets(0),
            AudioKey::Packets(1),
            AudioKey::Packets(u128::MAX),
            AudioKey::Packets(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef),
            AudioKey::Meta(u128::from(u64::MAX)),
            AudioKey::Meta(u128::MAX),
        ] {
            assert_eq!(AudioKey::from_id(&key.id()), Ok(key));
        }
    }

    #[test]
    fn track_ref_is_local_and_round_trips() {
        for key in [
            AudioKey::FlacMd5([0xab; 16]),
            AudioKey::Packets(7),
            AudioKey::Meta(9),
        ] {
            let track = key.track_ref();
            assert_eq!(track.source(), "local");
            assert_eq!(track.source(), LOCAL_SOURCE_KEY);
            assert_eq!(track.id(), key.id());
            assert_eq!(track.as_str(), format!("local:{}", key.id()));
            assert_eq!(AudioKey::from_id(track.id()), Ok(key));
        }
    }

    #[test]
    fn malformed_ids_are_rejected() {
        let a = "a".repeat(26);
        let cases: &[(&str, AudioKeyIdError)] = &[
            ("", AudioKeyIdError::Length),
            ("f", AudioKeyIdError::Length),
            ("faaaaaaaaaaaaaaaaaaaaaaaa", AudioKeyIdError::Length),
            ("faaaaaaaaaaaaaaaaaaaaaaaaaaa", AudioKeyIdError::Length),
            ("xaaaaaaaaaaaaaaaaaaaaaaaaaa", AudioKeyIdError::Method('x')),
            ("Faaaaaaaaaaaaaaaaaaaaaaaaaa", AudioKeyIdError::Method('F')),
            ("faaaaaaaaaaaaaaaaaaaaaaaaa1", AudioKeyIdError::Encoding),
            ("faaaaaaaaaaaaaaaaaaaaaaaaaA", AudioKeyIdError::Encoding),
            ("faaaaaaaaaaaaaaaaaaaaaaaaa0", AudioKeyIdError::Encoding),
        ];
        for (id, expected) in cases {
            assert_eq!(AudioKey::from_id(id), Err(*expected), "{id}");
        }
        // 26 digits = 130 bits; the last two bits are padding and must be 0.
        assert_eq!(
            AudioKey::from_id(&format!("p{}b", &a[1..])),
            Err(AudioKeyIdError::Encoding)
        );
        assert_eq!(
            AudioKey::from_id(&format!("p{a}")),
            Ok(AudioKey::Packets(0))
        );
    }

    #[test]
    fn meta_is_stable_and_depends_on_every_field() {
        let duration = Duration::from_millis(191_000);
        let base = AudioKey::meta(duration, "Title", "Artist", "Album");
        assert_eq!(base, AudioKey::meta(duration, "Title", "Artist", "Album"));
        assert_eq!(base.method(), 'm');
        assert_ne!(
            base,
            AudioKey::meta(Duration::from_millis(191_001), "Title", "Artist", "Album")
        );
        assert_ne!(base, AudioKey::meta(duration, "Other", "Artist", "Album"));
        assert_ne!(base, AudioKey::meta(duration, "Title", "Other", "Album"));
        assert_ne!(base, AudioKey::meta(duration, "Title", "Artist", "Other"));
        // Field boundaries are hashed: "ab"+"c" must differ from "a"+"bc".
        assert_ne!(
            AudioKey::meta(duration, "ab", "c", "d"),
            AudioKey::meta(duration, "a", "bc", "d")
        );
    }

    #[test]
    fn syncsafe_accepts_only_seven_bit_bytes() {
        assert_eq!(syncsafe_u32(&[0, 0, 0, 0]), Some(0));
        assert_eq!(syncsafe_u32(&[0, 0, 0, 127]), Some(127));
        assert_eq!(syncsafe_u32(&[0, 0, 1, 0]), Some(128));
        assert_eq!(syncsafe_u32(&[0x7f, 0x7f, 0x7f, 0x7f]), Some(0x0fff_ffff));
        assert_eq!(syncsafe_u32(&[0x80, 0, 0, 0]), None);
        assert_eq!(syncsafe_u32(&[0, 0, 0]), None);
    }
}
