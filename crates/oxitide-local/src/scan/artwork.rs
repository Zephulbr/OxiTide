//! Artwork choice per V2-D30: the embedded front cover first, else a folder
//! image; the scan option flips the order. A folder image stands for an album
//! only in a folder that holds one album: in a folder of several (a whole
//! collection in one flat folder, say) it is nobody's cover, and each file keeps
//! its embedded one. Images are deduplicated by content hash, and a folder image
//! is read and hashed at most once per directory per scan, however many files in
//! it need it.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use oxitide_core::ArtRef;

use crate::index::{ArtOrigin, LocationArt};
use crate::tags::{self, Cover};

use super::files::ScanFiles;

/// One hashed folder image of a directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FolderArt {
    pub art: ArtRef,
    pub size: u64,
}

impl FolderArt {
    pub(crate) fn location_art(&self) -> LocationArt {
        LocationArt {
            art: self.art.clone(),
            origin: ArtOrigin::Folder,
            size: self.size,
        }
    }
}

/// The folder images seen so far, with `None` remembering a directory that has
/// none (so a missing image is not looked for once per file).
#[derive(Debug, Default)]
pub(crate) struct FolderArtCache {
    by_dir: HashMap<PathBuf, Option<FolderArt>>,
}

impl FolderArtCache {
    /// The folder image of `dir`, reading and hashing it on first use.
    ///
    /// An image that cannot be read counts as absent: artwork is optional and
    /// never fails a scan.
    pub(crate) fn get(&mut self, dir: &Path, files: &dyn ScanFiles) -> Option<&FolderArt> {
        self.by_dir
            .entry(dir.to_path_buf())
            .or_insert_with(|| {
                let path = files.folder_cover(dir)?;
                let bytes = files.read(&path).ok()?;
                Some(FolderArt {
                    art: tags::art_ref(&bytes),
                    size: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
                })
            })
            .as_ref()
    }
}

/// The embedded cover as a location art.
pub(crate) fn embedded_art(cover: &Cover) -> LocationArt {
    LocationArt {
        art: tags::art_ref(&cover.data),
        origin: ArtOrigin::Embedded,
        size: u64::try_from(cover.data.len()).unwrap_or(u64::MAX),
    }
}

/// The albums of one folder's files, as far as they are known: their album ids,
/// a file with no album title left out.
#[derive(Debug, Default)]
pub(crate) struct FolderAlbums {
    albums: HashSet<String>,
}

impl FolderAlbums {
    pub(crate) fn add(&mut self, album: Option<String>) {
        if let Some(album) = album {
            self.albums.insert(album);
        }
    }

    /// Whether the folder holds at most one album, so its folder image may stand
    /// for that album's cover.
    pub(crate) fn one_album(&self) -> bool {
        self.albums.len() <= 1
    }
}

impl FromIterator<String> for FolderAlbums {
    fn from_iter<I: IntoIterator<Item = String>>(albums: I) -> Self {
        Self {
            albums: albums.into_iter().collect(),
        }
    }
}

/// The art of one location.
///
/// `folder` is the folder image, and `None` for a folder that holds more than
/// one album ([`FolderAlbums::one_album`]). Callers look it up only when the option
/// prefers it or there is no embedded cover, so a library with embedded art never
/// opens its folder images. `prefer_folder` is V2-D30's setting, off by default.
/// The tag write path knows the art of the cover it just wrote and applies the same
/// rule.
pub(crate) fn choose_located(
    embedded: Option<LocationArt>,
    folder: Option<&FolderArt>,
    prefer_folder: bool,
) -> Option<LocationArt> {
    match (embedded, folder) {
        (Some(_embedded), Some(folder)) if prefer_folder => Some(folder.location_art()),
        (Some(embedded), _) => Some(embedded),
        (None, Some(folder)) => Some(folder.location_art()),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cover(bytes: &[u8]) -> Cover {
        Cover {
            mime: "image/jpeg".to_owned(),
            data: bytes.to_vec(),
        }
    }

    fn folder(bytes: &[u8]) -> FolderArt {
        FolderArt {
            art: tags::art_ref(bytes),
            size: bytes.len() as u64,
        }
    }

    fn choose(
        embedded: Option<Cover>,
        folder: Option<&FolderArt>,
        prefer_folder: bool,
    ) -> Option<LocationArt> {
        choose_located(embedded.as_ref().map(embedded_art), folder, prefer_folder)
    }

    #[test]
    fn a_folder_holds_one_album_until_a_second_one_turns_up() {
        let mut albums = FolderAlbums::default();
        assert!(albums.one_album(), "an empty folder");
        albums.add(None);
        albums.add(Some("bOne".to_owned()));
        albums.add(Some("bOne".to_owned()));
        assert!(albums.one_album(), "files with no album title do not count");
        albums.add(Some("bTwo".to_owned()));
        assert!(!albums.one_album());
        let collected: FolderAlbums = ["bOne".to_owned(), "bOne".to_owned()].into_iter().collect();
        assert!(collected.one_album());
    }

    #[test]
    fn embedded_art_comes_first_unless_the_option_flips_it() {
        let embedded = cover(b"embedded");
        let folder = folder(b"folder");

        let art = choose(Some(embedded.clone()), Some(&folder), false).expect("art");
        assert_eq!(art.origin, ArtOrigin::Embedded);
        assert_eq!(art.art, tags::art_ref(b"embedded"));
        assert_eq!(art.size, 8);

        let art = choose(Some(embedded.clone()), Some(&folder), true).expect("art");
        assert_eq!(art.origin, ArtOrigin::Folder);
        assert_eq!(art.art, tags::art_ref(b"folder"));
        assert_eq!(art.size, 6);

        // The preferred image is optional; the other one is the fallback.
        let art = choose(Some(embedded.clone()), None, true).expect("art");
        assert_eq!(art.origin, ArtOrigin::Embedded);
        let art = choose(None, Some(&folder), false).expect("art");
        assert_eq!(art.origin, ArtOrigin::Folder);
        assert_eq!(choose(None, None, false), None);
        assert_eq!(choose(None, None, true), None);
    }
}
