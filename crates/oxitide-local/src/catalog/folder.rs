//! Folder ids for the generic folder browser (V2-D41). An id names the library
//! root (its volume identity and the path inside the volume) and the folder's
//! path below that root. Callers treat it as opaque; it is hex-encoded so that
//! no character needs escaping in a URL, a JSON string or a log line, and
//! decoding is total: any text decodes to `None` instead of panicking.

use crate::volume::{LibraryRoot, VolumeId};

/// What a decoded folder id names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FolderTarget {
    pub(super) volume: VolumeId,
    pub(super) path_in_volume: String,
    /// The folder's path below the root, `""` for the root itself.
    pub(super) folder: String,
}

/// The id of `folder` (a path below `root`, `""` for the root).
pub(super) fn encode(root: &LibraryRoot, folder: &str) -> String {
    format!(
        "{}.{}.{}",
        hex(root.volume.as_str()),
        hex(&root.path_in_volume),
        hex(folder)
    )
}

/// The root and folder an id names, `None` when the text is not a folder id
/// this build could have produced.
pub(super) fn decode(id: &str) -> Option<FolderTarget> {
    let mut parts = id.split('.');
    let volume = unhex(parts.next()?)?;
    let path_in_volume = unhex(parts.next()?)?;
    let folder = unhex(parts.next()?)?;
    if parts.next().is_some() || !is_folder_path(&folder) {
        return None;
    }
    Some(FolderTarget {
        volume: VolumeId::from_stored(volume),
        path_in_volume,
        folder,
    })
}

/// One component of a stored relative path: a plain name, never empty, `.`,
/// `..`, a drive prefix or a root. Anything else would let a path leave its
/// root.
pub(super) fn is_normal_component(part: &str) -> bool {
    use std::path::Component;
    let mut components = std::path::Path::new(part).components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}

/// A folder path below a root: empty for the root, else `/`-separated normal
/// components.
pub(super) fn is_folder_path(path: &str) -> bool {
    path.is_empty() || path.split('/').all(is_normal_component)
}

fn hex(text: &str) -> String {
    text.bytes().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<String> {
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    let mut decoded = Vec::with_capacity(pairs.len());
    for pair in pairs {
        if !pair.iter().all(u8::is_ascii_hexdigit) {
            return None;
        }
        let digits = std::str::from_utf8(pair).ok()?;
        decoded.push(u8::from_str_radix(digits, 16).ok()?);
    }
    String::from_utf8(decoded).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(path: &str) -> LibraryRoot {
        LibraryRoot {
            volume: VolumeId::from_stored("win-guid:Volume{00000000-0000-0000-0000-000000000001}"),
            path_in_volume: path.to_owned(),
            label: None,
        }
    }

    #[test]
    fn an_id_round_trips_to_its_root_and_folder() {
        for (path, folder) in [
            ("Music", ""),
            ("Music", "Rock/Live 1990"),
            ("", "Ünïcode/ß"),
            ("Music/Ünï", "a"),
        ] {
            let id = encode(&root(path), folder);
            let target = decode(&id).expect("an encoded id decodes");
            assert_eq!(target.volume, root(path).volume);
            assert_eq!(target.path_in_volume, path);
            assert_eq!(target.folder, folder);
        }
    }

    #[test]
    fn an_id_is_plain_hex_and_dots() {
        let id = encode(&root("Music"), "Rock");
        assert!(
            id.bytes().all(|b| b == b'.' || b.is_ascii_hexdigit()),
            "{id}"
        );
    }

    #[test]
    fn damaged_or_foreign_ids_decode_to_none() {
        for bad in [
            "",
            "zz..",
            "6d.6d",
            "6d.6d.6d.6d",
            "6.6.6",
            "ff.ff.ff",
            "+1.+1.+1",
            "6d.6d.2e2e",
            "é.6d.",
        ] {
            assert_eq!(decode(bad), None, "{bad:?} decoded");
        }
    }

    #[test]
    fn a_folder_that_climbs_out_of_the_root_is_refused() {
        for folder in ["..", "a/../b", "/abs", "a//b", "a/./b"] {
            let id = encode(&root("Music"), folder);
            assert_eq!(decode(&id), None, "{folder:?} decoded");
        }
    }
}
