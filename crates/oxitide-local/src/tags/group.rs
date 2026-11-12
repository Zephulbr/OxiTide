//! Normalisation and the deterministic grouping keys of V2-D29.
//!
//! Album and artist ids are derived from their normalised grouping key, never
//! from a database row, so a rebuilt index reproduces them. Names are
//! length-prefixed and the key form is tagged before hashing: two different
//! field splits cannot collide.

use oxitide_core::{AlbumRef, ArtistRef};
use unicode_normalization::UnicodeNormalization;
use xxhash_rust::xxh3::Xxh3;

use crate::audio_key::LOCAL_SOURCE_KEY;
use crate::base32::base32_encode;

/// The NFC-composed, lowercase, whitespace-collapsed form used for grouping
/// only.
///
/// Composition is canonical (NFC), never compatibility folding (NFKC), so
/// names that differ on purpose stay different. NFC is applied before and
/// after lowercasing: lowercasing can leave a sequence that recomposes, and
/// the result must be idempotent.
pub fn normalize_name(name: &str) -> String {
    let composed: String = name.nfc().collect();
    let lower = composed.to_lowercase();
    let recomposed: String = lower.nfc().collect();
    let mut normalized = String::with_capacity(recomposed.len());
    let mut pending_space = false;
    for character in recomposed.chars() {
        if character.is_whitespace() {
            pending_space = !normalized.is_empty();
        } else {
            if pending_space {
                normalized.push(' ');
                pending_space = false;
            }
            normalized.push(character);
        }
    }
    normalized
}

/// Which grouping key an album has (V2-D29).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AlbumKey {
    /// An album artist is present: (normalised album artist, normalised title).
    AlbumArtist { album_artist: String, title: String },
    /// No album artist: (caller's folder key, normalised title).
    Folder { folder_key: String, title: String },
}

/// The album grouping key, or `None` when the file has no album title.
///
/// `folder_key` is the caller's stable identity for the file's directory. It
/// is used as given: two differently-cased paths are two folders, which keeps
/// a case-sensitive filesystem's albums apart. The caller supplies something
/// already stable across rescans (for example the root-relative path).
pub fn album_key(
    album_artist: Option<&str>,
    album_title: &str,
    folder_key: &str,
) -> Option<AlbumKey> {
    let title = normalize_name(album_title);
    if title.is_empty() {
        return None;
    }
    let album_artist = album_artist
        .map(normalize_name)
        .filter(|artist| !artist.is_empty());
    Some(match album_artist {
        Some(album_artist) => AlbumKey::AlbumArtist {
            album_artist,
            title,
        },
        None => AlbumKey::Folder {
            folder_key: folder_key.to_owned(),
            title,
        },
    })
}

/// Which grouping key an artist has (V2-D29).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ArtistKey {
    /// A MusicBrainz artist id; case-insensitive, so lowercased.
    MusicBrainz { id: String },
    /// The normalised artist name.
    Name { name: String },
}

/// The artist grouping key: the MusicBrainz id when the file has one for
/// that artist, else the normalised name. `None` only when both are empty.
pub fn artist_key(name: &str, musicbrainz_id: Option<&str>) -> Option<ArtistKey> {
    if let Some(id) = musicbrainz_id.map(str::trim).filter(|id| !id.is_empty()) {
        return Some(ArtistKey::MusicBrainz {
            id: id.to_ascii_lowercase(),
        });
    }
    let name = normalize_name(name);
    (!name.is_empty()).then_some(ArtistKey::Name { name })
}

/// The album-level compilation marker: the file's flag, or "Various Artists".
/// It marks the album and does not change its key.
pub fn is_compilation(compilation: bool, album_artist: Option<&str>) -> bool {
    compilation || album_artist.is_some_and(|artist| normalize_name(artist) == "various artists")
}

/// `local:<letter><base32(XXH3-128)>`, the same shape as an audio key id.
fn hashed_id(letter: char, form: u8, parts: &[&str]) -> String {
    let mut hasher = Xxh3::new();
    hasher.update(&[form]);
    for part in parts {
        hasher.update(&(part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    let mut id = String::with_capacity(27);
    id.push(letter);
    id.push_str(&base32_encode(&hasher.digest128().to_be_bytes()));
    id
}

/// The stable `local:b…` ref of an album key.
pub fn album_ref(key: &AlbumKey) -> AlbumRef {
    let (form, parts) = match key {
        AlbumKey::AlbumArtist {
            album_artist,
            title,
        } => (1, vec![album_artist.as_str(), title.as_str()]),
        AlbumKey::Folder { folder_key, title } => (2, vec![folder_key.as_str(), title.as_str()]),
    };
    let id = hashed_id('b', form, &parts);
    AlbumRef::new(LOCAL_SOURCE_KEY, &id)
        .expect("the local source key and a hashed album id are always a valid ref")
}

/// The stable `local:r…` ref of an artist key.
pub fn artist_ref(key: &ArtistKey) -> ArtistRef {
    let (form, parts) = match key {
        ArtistKey::MusicBrainz { id } => (1, vec![id.as_str()]),
        ArtistKey::Name { name } => (2, vec![name.as_str()]),
    };
    let id = hashed_id('r', form, &parts);
    ArtistRef::new(LOCAL_SOURCE_KEY, &id)
        .expect("the local source key and a hashed artist id are always a valid ref")
}
