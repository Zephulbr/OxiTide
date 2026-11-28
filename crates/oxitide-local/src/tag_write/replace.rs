//! V2-D33 step 5: putting the verified copy in place of the original, and the
//! free-space query of step 1. This is the only module of the write path that
//! calls the operating system directly.
//!
//! - **Windows:** `ReplaceFileW(original, copy, no backup,
//!   REPLACEFILE_IGNORE_MERGE_ERRORS)` keeps the original's creation time,
//!   attributes, security descriptor, alternate data streams and object id. A
//!   file another program holds without delete sharing fails with a sharing
//!   violation or "unable to remove replaced"; that is retried with a growing
//!   delay and then reported as in use. Any other failure (a volume that does
//!   not support `ReplaceFileW`, FAT and exFAT among them) falls back to
//!   `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)` after
//!   the attributes and the creation time of the original are copied onto the
//!   copy. The fallback also finishes the job when `ReplaceFileW` already
//!   removed the original but could not move the copy into its place (error
//!   1176): the copy is complete and verified, so it takes the original's name.
//! - **Unix:** the copy takes the original's mode and, as far as the process is
//!   allowed to, its owner and group; it is flushed, renamed over the original
//!   (atomic within one filesystem) and the directory is flushed. Extended
//!   attributes are not carried (V2-D33). This path is not compiled on
//!   Windows; the Linux gates are an open item.

#[cfg(windows)]
use std::time::Duration;

#[cfg(any(windows, unix))]
use super::{ReplaceMethod, WritePolicy};

/// Why the replace did not happen. The original is untouched in both cases.
#[derive(Debug)]
pub(super) enum ReplaceFailure {
    /// Another program holds the file open without allowing it to be replaced,
    /// and the retries ran out. Only the Windows path detects this; a Unix
    /// rename does not wait on other programs' handles.
    #[cfg_attr(not(windows), allow(dead_code))]
    InUse,
    Other {
        code: Option<i32>,
        message: String,
    },
}

/// The longest wait between two attempts (the Windows in-use retries).
#[cfg(windows)]
const MAX_DELAY: Duration = Duration::from_secs(2);

#[cfg(windows)]
pub(super) use windows_impl::{free_space, replace};

#[cfg(unix)]
pub(super) use unix_impl::{free_space, replace};

#[cfg(windows)]
mod windows_impl {
    use std::fs::{self, OpenOptions};
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::{FileTimesExt, MetadataExt};
    use std::path::{Path, PathBuf};
    use std::thread;

    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, MoveFileExW, ReplaceFileW, SetFileAttributesW,
        FILE_FLAGS_AND_ATTRIBUTES, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        REPLACEFILE_IGNORE_MERGE_ERRORS,
    };

    use super::{ReplaceFailure, ReplaceMethod, WritePolicy, MAX_DELAY};

    const ERROR_SHARING_VIOLATION: i32 = 32;
    const ERROR_LOCK_VIOLATION: i32 = 33;
    const ERROR_UNABLE_TO_REMOVE_REPLACED: i32 = 1175;

    /// The attributes a copy takes over from the original; the others (the
    /// directory, reparse and read-only bits among them) are the copy's own.
    const CARRIED_ATTRIBUTES: u32 = 0x2 /* hidden */ | 0x4 /* system */ | 0x20 /* archive */
        | 0x2000 /* not content indexed */;

    pub(in crate::tag_write) fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    /// The path in `\\?\` form, which the Win32 calls below accept beyond
    /// 260 characters. The file itself may not exist yet, so its folder is
    /// resolved and the name joined on.
    fn verbatim(path: &Path) -> io::Result<PathBuf> {
        let name = path
            .file_name()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
        let parent = match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        Ok(fs::canonicalize(parent)?.join(name))
    }

    /// The Win32 error behind a `windows` error (`HRESULT_FROM_WIN32`).
    fn win32_code(error: &windows::core::Error) -> i32 {
        error.code().0 & 0xFFFF
    }

    pub(in crate::tag_write) fn is_in_use(code: i32) -> bool {
        matches!(
            code,
            ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION | ERROR_UNABLE_TO_REMOVE_REPLACED
        )
    }

    pub(in crate::tag_write) fn free_space(dir: &Path) -> Option<u64> {
        let dir = verbatim(&dir.join("x")).ok()?;
        let dir = dir.parent()?;
        let wide = wide(dir);
        let mut available = 0u64;
        // SAFETY: `wide` is NUL-terminated and outlives the call; `available`
        // is a valid, writable u64 and the two optional outputs are null.
        unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut available), None, None) }
            .ok()?;
        Some(available)
    }

    pub(in crate::tag_write) fn replace_file(original: &[u16], copy: &[u16]) -> Result<(), i32> {
        // SAFETY: both names are NUL-terminated and outlive the call; no backup
        // name is given (a null PCWSTR) and the two reserved arguments are None.
        unsafe {
            ReplaceFileW(
                PCWSTR(original.as_ptr()),
                PCWSTR(copy.as_ptr()),
                PCWSTR::null(),
                REPLACEFILE_IGNORE_MERGE_ERRORS,
                None,
                None,
            )
        }
        .map_err(|error| win32_code(&error))
    }

    /// The fallback: carry the original's attributes and creation time over to
    /// the copy, then move it over the original. Also the recovery for the one
    /// `ReplaceFileW` failure that removes the original first.
    pub(in crate::tag_write) fn replace_by_move(original: &Path, copy: &Path) -> Result<(), i32> {
        if let Ok(metadata) = fs::metadata(original) {
            let attributes = metadata.file_attributes() & CARRIED_ATTRIBUTES;
            let wide_copy = wide(copy);
            // SAFETY: `wide_copy` is NUL-terminated and outlives the call. A
            // failure only means the attributes are not carried over.
            let _ = unsafe {
                SetFileAttributesW(
                    PCWSTR(wide_copy.as_ptr()),
                    FILE_FLAGS_AND_ATTRIBUTES(attributes),
                )
            };
            if let Ok(created) = metadata.created() {
                if let Ok(file) = OpenOptions::new().write(true).open(copy) {
                    let _ = file.set_times(fs::FileTimes::new().set_created(created));
                }
            }
        }
        let (original, copy) = (wide(original), wide(copy));
        // SAFETY: both names are NUL-terminated and outlive the call.
        unsafe {
            MoveFileExW(
                PCWSTR(copy.as_ptr()),
                PCWSTR(original.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }
        .map_err(|error| win32_code(&error))
    }

    fn other(code: i32) -> ReplaceFailure {
        ReplaceFailure::Other {
            code: Some(code),
            message: io::Error::from_raw_os_error(code).to_string(),
        }
    }

    pub(in crate::tag_write) fn replace(
        original: &Path,
        copy: &Path,
        policy: &WritePolicy,
    ) -> Result<ReplaceMethod, ReplaceFailure> {
        let (original, copy) = match (verbatim(original), verbatim(copy)) {
            (Ok(original), Ok(copy)) => (original, copy),
            (Err(error), _) | (_, Err(error)) => {
                return Err(ReplaceFailure::Other {
                    code: error.raw_os_error(),
                    message: error.to_string(),
                })
            }
        };
        let (wide_original, wide_copy) = (wide(&original), wide(&copy));
        let attempts = policy.in_use_attempts.max(1);
        let mut delay = policy.in_use_delay;
        for attempt in 1..=attempts {
            match replace_file(&wide_original, &wide_copy) {
                Ok(()) => return Ok(ReplaceMethod::ReplaceFile),
                Err(code) if is_in_use(code) => {
                    if attempt == attempts {
                        return Err(ReplaceFailure::InUse);
                    }
                    thread::sleep(delay);
                    delay = (delay * 2).min(MAX_DELAY);
                }
                Err(code) => {
                    return match replace_by_move(&original, &copy) {
                        Ok(()) => Ok(ReplaceMethod::MoveFile),
                        Err(moved) if is_in_use(moved) => Err(ReplaceFailure::InUse),
                        Err(_) => Err(other(code)),
                    }
                }
            }
        }
        Err(ReplaceFailure::InUse)
    }
}

#[cfg(unix)]
mod unix_impl {
    use std::fs::{self, File};
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;

    use super::{ReplaceFailure, ReplaceMethod, WritePolicy};

    // `f_bavail` and `f_frsize` are 64-bit on 64-bit Linux and narrower
    // elsewhere; the casts are for the targets where they are not `u64`.
    #[cfg(target_os = "linux")]
    #[allow(clippy::unnecessary_cast)]
    pub(in crate::tag_write) fn free_space(dir: &Path) -> Option<u64> {
        use std::os::unix::ffi::OsStrExt;

        let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
        let mut stat = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
        // SAFETY: `path` is NUL-terminated and `stat` is a writable, zeroed
        // `statvfs` that the call fills in when it returns 0.
        let status = unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) };
        if status != 0 {
            return None;
        }
        // SAFETY: the call succeeded, so `stat` is initialised.
        let stat = unsafe { stat.assume_init() };
        Some((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
    }

    #[cfg(not(target_os = "linux"))]
    pub(in crate::tag_write) fn free_space(_dir: &Path) -> Option<u64> {
        None
    }

    fn failure(error: std::io::Error) -> ReplaceFailure {
        ReplaceFailure::Other {
            code: error.raw_os_error(),
            message: error.to_string(),
        }
    }

    pub(in crate::tag_write) fn replace(
        original: &Path,
        copy: &Path,
        _policy: &WritePolicy,
    ) -> Result<ReplaceMethod, ReplaceFailure> {
        let metadata = fs::metadata(original).map_err(failure)?;
        fs::set_permissions(copy, metadata.permissions()).map_err(failure)?;
        // Best effort: only root may give a file to another owner.
        let _ = std::os::unix::fs::chown(copy, Some(metadata.uid()), Some(metadata.gid()));
        File::open(copy)
            .and_then(|file| file.sync_all())
            .map_err(failure)?;
        fs::rename(copy, original).map_err(failure)?;
        if let Some(dir) = original.parent() {
            let dir = if dir.as_os_str().is_empty() {
                Path::new(".")
            } else {
                dir
            };
            // The rename is done; a directory that cannot be flushed does not
            // undo it.
            let _ = File::open(dir).and_then(|dir| dir.sync_all());
        }
        Ok(ReplaceMethod::Rename)
    }
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn a_file_held_without_delete_sharing_fails_with_a_retryable_code() {
        use std::fs;
        use std::os::windows::fs::OpenOptionsExt;

        use super::windows_impl::{is_in_use, replace_file, wide};

        let dir = std::env::temp_dir().join(format!("oxitide-replace-held-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let original = dir.join("a.bin");
        let copy = dir.join(".a.bin.oxitide-tmp");
        fs::write(&original, b"old contents").unwrap();
        fs::write(&copy, b"new contents").unwrap();
        // FILE_SHARE_READ | FILE_SHARE_WRITE: no delete sharing.
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(1 | 2)
            .open(&original)
            .unwrap();
        let code = replace_file(&wide(&original), &wide(&copy)).unwrap_err();
        eprintln!("ReplaceFileW on a file held without delete sharing: error {code}");
        assert!(is_in_use(code), "error {code} is not treated as in use");
        // Both names kept their contents.
        assert_eq!(fs::read(&original).unwrap(), b"old contents");
        assert_eq!(fs::read(&copy).unwrap(), b"new contents");
        drop(held);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn a_copy_held_without_delete_sharing_also_fails_with_a_retryable_code() {
        use std::fs;
        use std::os::windows::fs::OpenOptionsExt;

        use super::windows_impl::{is_in_use, replace_file, wide};

        let dir = std::env::temp_dir().join(format!("oxitide-replace-copy-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let original = dir.join("a.bin");
        let copy = dir.join(".a.bin.oxitide-tmp");
        fs::write(&original, b"old contents").unwrap();
        fs::write(&copy, b"new contents").unwrap();
        // Another program (a backup tool, an indexer) holds the copy without
        // delete sharing.
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(1 | 2)
            .open(&copy)
            .unwrap();
        let code = replace_file(&wide(&original), &wide(&copy)).unwrap_err();
        eprintln!("ReplaceFileW with the copy held without delete sharing: error {code}");
        assert!(is_in_use(code), "error {code} is not treated as in use");
        assert_eq!(fs::read(&original).unwrap(), b"old contents");
        assert_eq!(fs::read(&copy).unwrap(), b"new contents");
        drop(held);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn the_move_fallback_keeps_the_creation_time_and_attributes() {
        use std::fs;
        use std::os::windows::fs::MetadataExt;
        use std::time::Duration;

        let dir = std::env::temp_dir().join(format!("oxitide-replace-move-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let original = dir.join("a.bin");
        let copy = dir.join(".a.bin.oxitide-tmp");
        fs::write(&original, b"old contents").unwrap();
        // Give the original a hidden attribute, and make the copy younger.
        let wide: Vec<u16> = {
            use std::os::windows::ffi::OsStrExt;
            original
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect()
        };
        // SAFETY: `wide` is NUL-terminated and outlives the call.
        unsafe {
            windows::Win32::Storage::FileSystem::SetFileAttributesW(
                windows::core::PCWSTR(wide.as_ptr()),
                windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0x2 | 0x20),
            )
            .unwrap();
        }
        let created = fs::metadata(&original).unwrap().created().unwrap();
        std::thread::sleep(Duration::from_millis(50));
        fs::write(&copy, b"new contents").unwrap();
        assert_ne!(fs::metadata(&copy).unwrap().created().unwrap(), created);

        super::windows_impl::replace_by_move(&original, &copy).unwrap();

        assert_eq!(fs::read(&original).unwrap(), b"new contents");
        assert!(!copy.exists(), "the copy took the original's name");
        let metadata = fs::metadata(&original).unwrap();
        assert_eq!(metadata.created().unwrap(), created, "creation time kept");
        assert_eq!(metadata.file_attributes() & 0x2, 0x2, "hidden kept");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn the_move_fallback_recovers_when_the_original_is_already_gone() {
        use std::fs;

        let dir = std::env::temp_dir().join(format!("oxitide-replace-gone-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let original = dir.join("a.bin");
        let copy = dir.join(".a.bin.oxitide-tmp");
        fs::write(&copy, b"verified copy").unwrap();
        // ReplaceFileW error 1176 leaves exactly this: no original, a copy.
        super::windows_impl::replace_by_move(&original, &copy).unwrap();
        assert_eq!(fs::read(&original).unwrap(), b"verified copy");
        assert!(!copy.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn free_space_answers_for_a_real_folder() {
        let dir = std::env::temp_dir();
        let space = super::free_space(&dir);
        // Every supported platform has the query; a folder that exists has room
        // for at least a few bytes.
        assert!(space.is_some_and(|bytes| bytes > 0), "{space:?}");
    }
}
