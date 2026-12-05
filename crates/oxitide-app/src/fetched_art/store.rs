//! The downloaded pictures (V2-D44): files named by the content hash a `local` art ref
//! carries, so the `oxiart` protocol serves them like a cover read from a library file.
//! They live in the data folder beside `local.db`, never on a library volume.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use oxitide_core::ArtRef;
use oxitide_local::audio_key::LOCAL_SOURCE_KEY;
use oxitide_local::tags::art_ref;

/// The folder's name in the data root.
pub const FOLDER_NAME: &str = "fetched-art";

const EXTENSION: &str = "img";

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// The downloaded pictures' folder.
#[derive(Debug, Clone)]
pub struct ImageStore {
    dir: PathBuf,
}

impl ImageStore {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Keeps `bytes` and returns their ref. The file appears under its name only by a
    /// rename, so a reader never sees a part-written picture; the same picture saved
    /// twice is one file.
    pub fn save(&self, bytes: &[u8]) -> io::Result<ArtRef> {
        let art = art_ref(bytes);
        let target = self.path_of(art.id());
        if fs::metadata(&target).is_ok_and(|meta| meta.len() == bytes.len() as u64) {
            return Ok(art);
        }
        fs::create_dir_all(&self.dir)?;
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temp = self.dir.join(format!(
            "{}.{}-{sequence}.tmp",
            art.id(),
            std::process::id()
        ));
        let written = (|| {
            let mut file = fs::File::create(&temp)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, &target)
        })();
        if written.is_err() {
            let _ = fs::remove_file(&temp);
        }
        written.map(|()| art)
    }

    /// The bytes of `art`, when the store holds a file that still hashes to it.
    pub fn read(&self, art: &ArtRef) -> Option<Vec<u8>> {
        if !art.is_source(LOCAL_SOURCE_KEY) || !is_plain_id(art.id()) {
            return None;
        }
        let bytes = fs::read(self.path_of(art.id())).ok()?;
        (art_ref(&bytes) == *art).then_some(bytes)
    }

    /// Removes every picture no row names any more (`keep` holds the ids still named),
    /// and any temporary file. Returns how many files went.
    pub fn sweep(&self, keep: &HashSet<String>) -> io::Result<usize> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(error) => return Err(error),
        };
        let mut removed = 0;
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let stale = if name.ends_with(".tmp") {
                true
            } else if let Some(id) = name.strip_suffix(&format!(".{EXTENSION}")) {
                !keep.contains(id)
            } else {
                false
            };
            if stale && fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
        Ok(removed)
    }

    fn path_of(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.{EXTENSION}"))
    }
}

/// An id that is safe as a file name: letters and digits only.
fn is_plain_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// The store in `data_root`.
pub fn in_data_root(data_root: &Path) -> ImageStore {
    ImageStore::new(data_root.join(FOLDER_NAME))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_picture_is_read_back_by_its_ref_and_swept_once_unnamed() {
        let dir = crate::test_dirs::scratch_path("fetched-store");
        let store = ImageStore::new(dir.clone());
        let art = store.save(b"picture").unwrap();
        assert_eq!(art, art_ref(b"picture"));
        assert_eq!(
            store.save(b"picture").unwrap(),
            art,
            "saved twice, one file"
        );
        assert_eq!(store.read(&art).as_deref(), Some(&b"picture"[..]));

        // A file whose bytes changed is not that picture any more.
        fs::write(store.path_of(art.id()), b"edited").unwrap();
        assert_eq!(store.read(&art), None);
        store.save(b"picture").unwrap();

        let tidal = ArtRef::new("tidal", "0a1b").unwrap();
        assert_eq!(store.read(&tidal), None, "only local refs");
        fs::write(dir.join("leftover.1-2.tmp"), b"x").unwrap();
        fs::write(dir.join("notes.txt"), b"x").unwrap();

        let keep: HashSet<String> = [art.id().to_owned()].into_iter().collect();
        assert_eq!(store.sweep(&keep).unwrap(), 1, "the temporary file");
        assert!(store.read(&art).is_some());
        assert_eq!(store.sweep(&HashSet::new()).unwrap(), 1);
        assert_eq!(store.read(&art), None);
        assert!(
            dir.join("notes.txt").exists(),
            "a file the store did not write stays"
        );
        let _ = fs::remove_dir_all(dir);
    }
}
