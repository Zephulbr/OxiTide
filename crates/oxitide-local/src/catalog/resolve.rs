//! The engine's resolver: a track ref to the file the engine opens (V2-D25,
//! V2-D35), and the cache of resolved library roots it uses.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use oxitide_core::{Resolved, SourceError, StreamSource, TrackRef};

use super::folder::is_normal_component;
use super::LocalCatalog;
use crate::audio_key::LOCAL_SOURCE_KEY;
use crate::index::{LocalLocation, LocationKey};
use crate::volume::{LibraryRoot, VolumeId, VolumeLookup};

/// Resolved library roots, keyed by their stored identity.
///
/// A root is cached only while its volume is mounted: an absent volume is
/// asked again each time, so a drive that comes back is found without a
/// restart. A cached root that no longer holds a file is refreshed by
/// [`RootCache::refresh`] before the file is written off.
pub(super) struct RootCache {
    lookup: Arc<dyn VolumeLookup + Send + Sync>,
    resolved: Mutex<HashMap<(VolumeId, String), PathBuf>>,
}

impl RootCache {
    pub(super) fn new(lookup: Arc<dyn VolumeLookup + Send + Sync>) -> Self {
        Self {
            lookup,
            resolved: Mutex::new(HashMap::new()),
        }
    }

    /// The root's folder now, from the cache when it is there.
    pub(super) fn cached(&self, root: &LibraryRoot) -> Option<PathBuf> {
        let key = root_key(root);
        if let Some(path) = self.map().get(&key) {
            return Some(path.clone());
        }
        self.refresh(root)
    }

    /// Asks the OS again and replaces the cached folder (or drops it when the
    /// volume is absent).
    pub(super) fn refresh(&self, root: &LibraryRoot) -> Option<PathBuf> {
        let fresh = root.resolve(self.lookup.as_ref());
        let key = root_key(root);
        let mut resolved = self.map();
        match &fresh {
            Some(path) => {
                resolved.insert(key, path.clone());
            }
            None => {
                resolved.remove(&key);
            }
        }
        fresh
    }

    fn map(&self) -> MutexGuard<'_, HashMap<(VolumeId, String), PathBuf>> {
        self.resolved
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn root_key(root: &LibraryRoot) -> (VolumeId, String) {
    (root.volume.clone(), root.path_in_volume.clone())
}

/// What one location's file turned out to be.
enum Located {
    /// The file is there.
    Found(PathBuf),
    /// The root is present and the file is not: the location is marked
    /// unavailable and the next copy is tried (V2-D35).
    Vanished,
    /// The file cannot be judged now: its volume is absent, the path is not a
    /// usable one, or the OS refused the check. Nothing is written for it.
    Unusable,
}

/// The file a location names, read from its root's current folder.
///
/// A file that is gone under a cached root may only be gone because the drive
/// letter moved, so the root is looked up again before the file is written
/// off.
fn locate(roots: &RootCache, location: &LocalLocation) -> Located {
    let Some(relative) = relative_path(&location.relative_path) else {
        return Located::Unusable;
    };
    let Some(base) = roots.cached(&location.root) else {
        return Located::Unusable;
    };
    match file_state(&base.join(&relative)) {
        FileState::File(path) => return Located::Found(path),
        FileState::Unusable => return Located::Unusable,
        FileState::Missing => {}
    }
    let Some(fresh) = roots.refresh(&location.root) else {
        return Located::Unusable;
    };
    match file_state(&fresh.join(&relative)) {
        FileState::File(path) => Located::Found(path),
        FileState::Unusable => Located::Unusable,
        FileState::Missing => Located::Vanished,
    }
}

enum FileState {
    File(PathBuf),
    Missing,
    Unusable,
}

fn file_state(path: &Path) -> FileState {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => FileState::File(path.to_path_buf()),
        // A folder where the file was is the same as the file being gone.
        Ok(_) => FileState::Missing,
        Err(error) if error.kind() == io::ErrorKind::NotFound => FileState::Missing,
        Err(_) => FileState::Unusable,
    }
}

/// A stored relative path as a path under a root. Every component must be a
/// plain name: a stored `..` or a drive prefix must never leave the root.
pub(crate) fn relative_path(stored: &str) -> Option<PathBuf> {
    let mut path = PathBuf::new();
    for part in stored.split('/') {
        if !is_normal_component(part) {
            return None;
        }
        path.push(part);
    }
    Some(path)
}

impl LocalCatalog {
    /// The file the engine should open for `track`: the primary copy first,
    /// then the other available copies (V2-D6, V2-D35). A copy whose file is
    /// gone is marked unavailable in the index, one write, and the next copy is
    /// tried.
    pub(super) fn resolve_track(&self, track: &TrackRef) -> Result<Resolved, SourceError> {
        if track.source() != LOCAL_SOURCE_KEY {
            return Err(SourceError::NotFound(format!(
                "{track} is not a local track"
            )));
        }
        let found = self
            .index
            .track(track)
            .map_err(|error| SourceError::Other(error.to_string()))?
            .ok_or_else(|| {
                SourceError::Unavailable(format!("{track} is not in the local library"))
            })?;
        for location in &found.locations {
            match locate(&self.resolved, location) {
                Located::Found(path) => {
                    return Ok(Resolved {
                        stream: StreamSource::File(path),
                        replay_gain: location.replay_gain,
                        format: Some(found.format.clone()),
                    });
                }
                Located::Vanished => self.mark_vanished(location),
                Located::Unusable => {}
            }
        }
        Err(SourceError::Unavailable(format!(
            "{track} has no copy whose file is available"
        )))
    }

    /// Marks a vanished location unavailable. The write is best effort: if it
    /// fails the location is simply tried again on the next play, and the next
    /// scan of its root corrects the flag either way.
    fn mark_vanished(&self, location: &LocalLocation) {
        let key = LocationKey {
            root: location.root.clone(),
            relative_path: location.relative_path.clone(),
        };
        let _ = self.index.set_location_available(&key, false);
    }

    /// The file a location names, when it is there now. Asking where the root's
    /// volume is mounted is an OS query, so call this on the blocking pool, never
    /// on the reader thread or an async worker. A file that is gone is not written
    /// off here: playback and the scanner do that (V2-D35), and a cover request
    /// does not write to the index.
    pub fn art_file(&self, location: &LocalLocation) -> Option<PathBuf> {
        match locate(&self.resolved, location) {
            Located::Found(path) => Some(path),
            Located::Vanished | Located::Unusable => None,
        }
    }

    /// The absolute path of a location's file under its root's folder, as the volume
    /// is mounted now. The root is looked up again rather than read from the cache,
    /// so a drive that has gone is not reported as mounted. The stored path must name
    /// plain components, as the resolver requires. The file itself is not checked
    /// (`art_file` checks it), and nothing is written to the index. The lookup asks
    /// the OS, so call this on the blocking pool.
    pub fn location_path(&self, location: &LocalLocation) -> Option<PathBuf> {
        let relative = relative_path(&location.relative_path)?;
        let base = self.resolved.refresh(&location.root)?;
        Some(base.join(relative))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;
    use crate::index::{ArtOrigin, Index, LocationArt, LocationKey, NewLocation};
    use crate::tags::{art_ref, FileTags};
    use crate::volume::{VolumeError, VolumeInfo, VolumeKind, VolumeLocation};

    /// Mounted volumes that do not change between the test's calls.
    struct Mounted(Vec<VolumeInfo>);

    impl VolumeLookup for Mounted {
        fn volumes(&self) -> Result<Vec<VolumeInfo>, VolumeError> {
            Ok(self.0.clone())
        }

        fn locate(&self, path: &Path) -> Result<VolumeLocation, VolumeError> {
            Err(VolumeError::NoVolume(path.display().to_string()))
        }
    }

    #[test]
    fn a_location_file_and_path_are_read_from_the_volume_as_it_is_mounted_now() {
        let dir = std::env::temp_dir().join(format!("oxitide-art-file-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("Music")).unwrap();
        let file = dir.join("Music").join("one.flac");
        fs::write(&file, b"audio").unwrap();

        let volume = VolumeId::from_stored("linux-uuid:00000000-0000-0000-0000-00000000000d");
        let root = LibraryRoot {
            volume: volume.clone(),
            path_in_volume: "Music".to_owned(),
            label: None,
        };
        let mounted = |mount: Option<&Path>| -> Arc<dyn VolumeLookup + Send + Sync> {
            Arc::new(Mounted(
                mount
                    .map(|mount| VolumeInfo {
                        id: Some(volume.clone()),
                        mount_point: mount.to_path_buf(),
                        label: None,
                        kind: VolumeKind::Internal,
                    })
                    .into_iter()
                    .collect(),
            ))
        };
        let index = Arc::new(Index::open(dir.join("local.db")).unwrap().index);
        let cover = art_ref(b"cover");
        index
            .add_location(NewLocation {
                location: LocationKey {
                    root: root.clone(),
                    relative_path: "one.flac".to_owned(),
                },
                size: 5,
                mtime: 1,
                tags: FileTags::default(),
                art: Some(LocationArt {
                    art: cover.clone(),
                    origin: ArtOrigin::Folder,
                    size: 5,
                }),
            })
            .unwrap();
        let found = index.art_sources(&cover, 4).unwrap();
        assert_eq!(found.len(), 1);

        let catalog =
            LocalCatalog::new(Arc::clone(&index), mounted(Some(&dir)), vec![root.clone()]).unwrap();
        assert_eq!(catalog.art_file(&found[0]), Some(file.clone()));

        let absent = LocalCatalog::new(Arc::clone(&index), mounted(None), vec![root]).unwrap();
        assert_eq!(
            absent.art_file(&found[0]),
            None,
            "the volume is not mounted"
        );

        fs::remove_file(&file).unwrap();
        assert_eq!(catalog.art_file(&found[0]), None, "the file is gone");
        assert_eq!(
            index.art_sources(&cover, 4).unwrap().len(),
            1,
            "a cover read never marks a location unavailable"
        );
        assert_eq!(
            catalog.location_path(&found[0]),
            Some(file.clone()),
            "the path needs no file: it is where the file would be on the mounted volume"
        );
        assert_eq!(
            absent.location_path(&found[0]),
            None,
            "a volume that is not mounted has no path"
        );
        let mut escaping = found[0].clone();
        escaping.relative_path = "../one.flac".to_owned();
        assert_eq!(
            catalog.location_path(&escaping),
            None,
            "a stored path cannot leave its root"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
