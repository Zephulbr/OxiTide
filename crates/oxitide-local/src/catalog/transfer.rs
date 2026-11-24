//! Path lookups for M3U8 import and export (V2-D22): which indexed file a path
//! names, and where the files of indexed locations are now.
//!
//! The two path calls ask the OS about volumes, so they run on the blocking
//! pool, never on the reader thread or an async worker. Each asks about every
//! distinct folder or root once, not once per path.

use std::collections::HashMap;
use std::path::PathBuf;

use oxitide_core::{SourceError, TrackRef};

use super::folder::is_normal_component;
use super::LocalCatalog;
use crate::index::{LocalLocation, LocationKey};
use crate::volume::{VolumeId, VolumeLocation, VolumeLookup};

impl LocalCatalog {
    /// The library location each path names, by the volume it is on and its place in
    /// that volume: `None` for a path outside every configured root, on a volume the OS
    /// cannot place, or with no file name. Nothing is read from the files, and the
    /// index is not asked (see [`LocalCatalog::tracks_at`]). A path that spells its
    /// folders in another case than the index does gets no location: the caller falls
    /// back to the file's audio key. Asks the OS: blocking pool only.
    pub fn locations_of(
        &self,
        lookup: &dyn VolumeLookup,
        paths: &[PathBuf],
    ) -> Vec<Option<LocationKey>> {
        let roots = self.configured_roots().clone();
        let mut folders: HashMap<PathBuf, Option<VolumeLocation>> = HashMap::new();
        paths
            .iter()
            .map(|path| {
                let parent = path.parent()?;
                let name = path.file_name()?.to_str()?;
                let place = folders
                    .entry(parent.to_path_buf())
                    .or_insert_with(|| lookup.locate(parent).ok())
                    .as_ref()?;
                let volume = place.volume.id.as_ref()?;
                let in_volume = if place.path_in_volume.is_empty() {
                    name.to_owned()
                } else {
                    format!("{}/{name}", place.path_in_volume)
                };
                roots
                    .iter()
                    .filter(|root| root.volume == *volume)
                    .find_map(|root| {
                        let relative = below(&in_volume, &root.path_in_volume)?;
                        Some(LocationKey {
                            root: root.clone(),
                            relative_path: relative.to_owned(),
                        })
                    })
            })
            .collect()
    }

    /// The track each location carries, in the order given: `None` for a location the
    /// index does not hold (or one still indexing). One read on the reader thread
    /// (V2-D23).
    pub async fn tracks_at(
        &self,
        locations: Vec<LocationKey>,
    ) -> Result<Vec<Option<TrackRef>>, SourceError> {
        self.reader
            .run(move |index| index.location_tracks(&locations))
            .await
    }

    /// The file each location names under its root's folder as the volume is mounted
    /// now: `None` while the root's volume is absent or the stored path is not a
    /// usable one. Whether the file is there is not checked. Each root is asked once.
    /// Asks the OS: blocking pool only.
    pub fn files_of(&self, locations: &[LocalLocation]) -> Vec<Option<PathBuf>> {
        let mut bases: HashMap<(VolumeId, String), Option<PathBuf>> = HashMap::new();
        locations
            .iter()
            .map(|location| {
                let mut relative = PathBuf::new();
                for part in location.relative_path.split('/') {
                    if !is_normal_component(part) {
                        return None;
                    }
                    relative.push(part);
                }
                let key = (
                    location.root.volume.clone(),
                    location.root.path_in_volume.clone(),
                );
                let base = bases
                    .entry(key)
                    .or_insert_with(|| self.resolved.refresh(&location.root))
                    .as_ref()?;
                Some(base.join(relative))
            })
            .collect()
    }
}

/// `path` below `root` (both forward-slash, no outer separators), or `None` when it is
/// not strictly below it. The empty root is the volume itself.
fn below<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    let rest = if root.is_empty() {
        path
    } else {
        path.strip_prefix(root)?.strip_prefix('/')?
    };
    (!rest.is_empty()).then_some(rest)
}

#[cfg(test)]
mod tests {
    use super::below;

    #[test]
    fn a_path_is_below_a_root_only_on_a_whole_folder_name() {
        assert_eq!(below("Music/a/b.flac", "Music"), Some("a/b.flac"));
        assert_eq!(below("Music/b.flac", "Music"), Some("b.flac"));
        assert_eq!(below("b.flac", ""), Some("b.flac"));
        assert_eq!(
            below("Music2/b.flac", "Music"),
            None,
            "not a prefix of a name"
        );
        assert_eq!(below("Music", "Music"), None, "the root itself is no file");
        assert_eq!(below("Other/b.flac", "Music"), None);
    }
}
