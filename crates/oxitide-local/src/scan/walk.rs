//! Pure rules of the walk: which names are library files, which are our own
//! leftovers, and how a relative path is spelled.

use std::path::Path;

/// The suffix of a copy that a tag write was interrupted in (V2-D33).
pub(crate) const TEMP_SUFFIX: &str = ".oxitide-tmp";

/// The original file name of a leftover `.<name>.oxitide-tmp` file, or `None`
/// when `name` is not one.
///
/// The name must start with a dot and end with `.oxitide-tmp`; what remains in
/// between is the original name, extension included. The suffix is compared
/// case-insensitively because Windows file names are. The original must contain
/// a dot (every 2.0 audio file has an extension) and must not be `.` or `..`,
/// so a user's own `.notes.oxitide-tmp` is left alone.
pub(crate) fn leftover_temp(name: &str) -> Option<&str> {
    let rest = name.strip_prefix('.')?;
    let stem_len = rest.len().checked_sub(TEMP_SUFFIX.len())?;
    let suffix = rest.get(stem_len..)?;
    if !suffix.eq_ignore_ascii_case(TEMP_SUFFIX) {
        return None;
    }
    let original = &rest[..stem_len];
    if original.is_empty() || original == "." || original == ".." || !original.contains('.') {
        return None;
    }
    Some(original)
}

/// Whether `name` is one of the 2.0 audio formats (V2-D9). Case-insensitive:
/// `.FLAC` is the same format on a case-insensitive filesystem.
pub(crate) fn is_audio_file(name: &str) -> bool {
    let Some(extension) = Path::new(name).extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "flac" | "mp3" | "m4a" | "wav" | "aiff" | "aif" | "ogg" | "oga"
    )
}

/// Whether a path names a native FLAC file, whose key is usually free.
pub(crate) fn is_flac_file(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("flac"))
}

/// `dir` plus `name`, forward-slash separated, no leading or trailing slash.
pub(crate) fn join_relative(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else {
        let mut path = String::with_capacity(dir.len() + 1 + name.len());
        path.push_str(dir);
        path.push('/');
        path.push_str(name);
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_leftover_temp_file_is_recognised_by_its_exact_shape() {
        assert_eq!(leftover_temp(".x.flac.oxitide-tmp"), Some("x.flac"));
        assert_eq!(
            leftover_temp(".Some Song (Live) [2019].mp3.oxitide-tmp"),
            Some("Some Song (Live) [2019].mp3")
        );
        assert_eq!(
            leftover_temp(".x.flac.OXITIDE-TMP"),
            Some("x.flac"),
            "Windows file names are case-insensitive"
        );
        assert_eq!(
            leftover_temp("..hidden.flac.oxitide-tmp"),
            Some(".hidden.flac"),
            "the original may itself start with a dot"
        );
    }

    #[test]
    fn names_that_only_look_like_a_leftover_do_not_match() {
        for name in [
            // No leading dot: not one of ours, so it is the user's file.
            "x.flac.oxitide-tmp",
            // Nothing in between.
            ".oxitide-tmp",
            // The original has no extension, which a library audio file always
            // has: this is a name a user could plausibly choose.
            ".notes.oxitide-tmp",
            // Wrong suffix.
            ".x.flac.oxitide-tmp.bak",
            ".x.flac.tmp",
            ".x.flac.oxitide-tmp.oxitide",
            // Not a name at all.
            ".",
            "..",
            ".x.flac",
            // The dot is not the first character.
            "x..flac.oxitide-tmp",
        ] {
            assert_eq!(leftover_temp(name), None, "{name:?} must not match");
        }
    }

    #[test]
    fn audio_extensions_are_the_two_point_zero_set() {
        for name in [
            "a.flac", "a.FLAC", "a.mp3", "a.m4a", "a.wav", "a.aiff", "a.aif", "a.ogg", "a.oga",
            "a.AiFf",
        ] {
            assert!(is_audio_file(name), "{name}");
        }
        for name in [
            "a.txt",
            "a.flac.bak",
            "a.flac ",
            "a.opus",
            "a.ape",
            "a.wv",
            "a.dsf",
            "flac",
            ".flac",
            "a",
        ] {
            assert!(!is_audio_file(name), "{name}");
        }
    }

    #[test]
    fn flac_names_are_recognised_whatever_their_case() {
        assert!(is_flac_file("Album/a.flac"));
        assert!(is_flac_file("Album/a.FLAC"));
        assert!(!is_flac_file("Album/a.flac.bak"));
        assert!(!is_flac_file("Album/a.mp3"));
        assert!(!is_flac_file(".flac"));
    }

    #[test]
    fn relative_paths_use_forward_slashes() {
        assert_eq!(join_relative("", "a.flac"), "a.flac");
        assert_eq!(join_relative("Album", "a.flac"), "Album/a.flac");
        assert_eq!(
            join_relative("Album/Disc 1", "a.flac"),
            "Album/Disc 1/a.flac"
        );
    }
}
