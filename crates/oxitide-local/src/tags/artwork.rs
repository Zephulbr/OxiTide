//! Artwork inputs for the library (V2-D30): the embedded cover's bytes, the
//! folder image and the content-hash art ref. No decoding, no resizing, no
//! thumbnails.

use std::fs;
use std::path::{Path, PathBuf};

use lofty::file::TaggedFile;
use lofty::picture::{MimeType, Picture, PictureType};
use oxitide_core::ArtRef;
use xxhash_rust::xxh3::Xxh3;

use crate::audio_key::LOCAL_SOURCE_KEY;
use crate::base32::base32_encode;

use super::tags_in_priority;

/// One embedded picture, already loaded, with the MIME type the tag declared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cover {
    pub mime: String,
    pub data: Vec<u8>,
}

/// The front cover of `path`, else its first picture.
///
/// Formats without picture types (MP4's `covr`) always read back as `Other`,
/// so their first picture is the front cover here.
pub fn embedded_front_cover(path: &Path) -> Result<Option<Cover>, super::TagError> {
    super::read_tags_and_cover(path).map(|(_, cover)| cover)
}

/// The [`Cover`] of a parsed picture, sharing the MIME fallback.
pub(super) fn cover_from(picture: &Picture) -> Cover {
    Cover {
        mime: picture
            .mime_type()
            .map(MimeType::as_str)
            .unwrap_or("application/octet-stream")
            .to_owned(),
        data: picture.data().to_vec(),
    }
}

/// The first front cover in tag priority order, else the first picture of the
/// first tag that has one.
pub(super) fn front_or_first(file: &TaggedFile) -> Option<&Picture> {
    let tags = tags_in_priority(file);
    tags.iter()
        .find_map(|tag| {
            tag.pictures()
                .iter()
                .find(|picture| picture.pic_type() == PictureType::CoverFront)
        })
        .or_else(|| tags.iter().find_map(|tag| tag.pictures().first()))
}

/// The album folder image: `cover` / `folder` / `front` with `.jpg` /
/// `.jpeg` / `.png`, case-insensitively and in that priority.
pub fn folder_cover(dir: &Path) -> Option<PathBuf> {
    const NAMES: [&str; 3] = ["cover", "folder", "front"];
    const EXTENSIONS: [&str; 3] = ["jpg", "jpeg", "png"];

    let mut entries: Vec<(String, PathBuf)> = fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?.to_lowercase();
            Some((name, entry.path()))
        })
        .collect();
    // Directory order is filesystem-defined; sort by (name, path) so two
    // entries that lower-case to the same name still resolve deterministically.
    entries.sort();

    for name in NAMES {
        for extension in EXTENSIONS {
            let wanted = format!("{name}.{extension}");
            if let Some((_, path)) = entries.iter().find(|(file, _)| file == &wanted) {
                return Some(path.clone());
            }
        }
    }
    None
}

/// The content-hash art ref: `local:a<base32(XXH3-128 of the image bytes)>`.
pub fn art_ref(bytes: &[u8]) -> ArtRef {
    let mut hasher = Xxh3::new();
    hasher.update(bytes);
    let id = format!("a{}", base32_encode(&hasher.digest128().to_be_bytes()));
    ArtRef::new(LOCAL_SOURCE_KEY, &id)
        .expect("the local source key and a hashed art id are always a valid ref")
}
