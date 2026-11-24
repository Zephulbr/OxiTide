//! M3U8 playlist files (V2-D22): reading one into entries, writing one, and the file
//! rules around both. Pure: text in, entries out, and text out. Nothing here knows the
//! library or the index; `sources/playlist_transfer.rs` resolves entries to tracks.
//!
//! # What is accepted
//!
//! UTF-8, with or without a byte order mark; invalid bytes become U+FFFD. Lines end in
//! `\n` or `\r\n`. `#PLAYLIST:<name>` names the playlist, `#EXTINF:<seconds>,<label>` labels
//! the entry that follows it, and every other `#` line is skipped. A label does not outlive
//! a plain comment (a `#` line that is not an `#EXT…` directive), so a comment never hands
//! its neighbour's label to the next entry. A blank line is skipped.
//!
//! An entry line is a path (absolute, or relative to the playlist file's folder), a
//! `file:` URL, or something else. An `http(s)` URL, another URL scheme and a `file:` URL
//! naming another host are entries that cannot be resolved; they stay in the list so that
//! the report can name them. Paths are normalised lexically (`.` and `..`): the file system
//! is never asked here, and nothing is canonicalised, because that fails on a missing file
//! and turns a Windows path into a `\\?\` one.
//!
//! # What is written
//!
//! UTF-8, no BOM, `\n` line ends: `#EXTM3U`, `#PLAYLIST:<name>`, then per entry either
//! `#EXTINF:<seconds>,<artist> - <title>` and the absolute path, or one `# <artist> - <title>
//! (<why>)` comment for an entry with no file. A comment is not given an `#EXTINF`, so a
//! reader never pairs it with the next path. Names, artists and titles are written on one
//! line: control characters, line breaks among them, become spaces.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::playlists::NAME_MAX_CHARS;

/// The largest playlist file read, in bytes.
pub const MAX_BYTES: u64 = 10 * 1024 * 1024;
/// The most entries a playlist file may hold.
pub const MAX_ENTRIES: usize = 20_000;
/// The name given to a file whose name and `#PLAYLIST` say nothing.
const FALLBACK_NAME: &str = "playlist";
/// The longest file name stem an export suggests, in characters.
const FILE_NAME_MAX_CHARS: usize = 100;

/// Why an entry line cannot name a local file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unusable {
    /// An `http` or `https` address.
    Remote,
    /// Any other URL scheme, or a `file:` URL for another host.
    Url,
    /// A path that cannot be one (it holds a NUL).
    Path,
}

/// Where an entry line points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A file path, absolute and lexically normalised.
    File(PathBuf),
    /// A line that cannot be resolved to a file.
    Unusable(Unusable),
}

/// One entry of a playlist file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The line it was read from, counting from 1.
    pub line: u32,
    /// The text of the `#EXTINF` that labelled it, if any.
    pub label: Option<String>,
    /// The line as written, trimmed.
    pub text: String,
    pub target: Target,
}

/// A playlist file read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Parsed {
    /// The `#PLAYLIST` name, if the file has a usable one.
    pub name: Option<String>,
    pub entries: Vec<Entry>,
}

/// Why a file is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    TooLarge,
    TooManyEntries,
}

impl ParseError {
    /// The refusal, as the commands report it.
    pub fn message(self) -> String {
        match self {
            ParseError::TooLarge => format!(
                "that playlist file is larger than {} MB",
                MAX_BYTES / (1024 * 1024)
            ),
            ParseError::TooManyEntries => {
                format!("that playlist file lists more than {MAX_ENTRIES} entries")
            }
        }
    }
}

/// The text of a file's bytes: a leading UTF-8 byte order mark dropped, invalid bytes
/// replaced.
pub fn decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    String::from_utf8_lossy(bytes).into_owned()
}

/// The entries of a playlist file's text. `folder` is the file's own folder, which relative
/// paths are taken from. The count is bounded as the lines are read, so an oversized file
/// is refused before its entries are all built.
pub fn parse(text: &str, folder: &Path) -> Result<Parsed, ParseError> {
    if u64::try_from(text.len()).unwrap_or(u64::MAX) > MAX_BYTES {
        return Err(ParseError::TooLarge);
    }
    let mut parsed = Parsed::default();
    let mut label: Option<String> = None;
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(directive) = line.strip_prefix('#') {
            if let Some(name) = directive.strip_prefix("PLAYLIST:") {
                let name = one_line(name);
                if parsed.name.is_none() && !name.is_empty() {
                    parsed.name = Some(name);
                }
            } else if let Some(info) = directive.strip_prefix("EXTINF:") {
                label = extinf_label(info);
            } else if !directive.starts_with("EXT") {
                label = None;
            }
            continue;
        }
        if parsed.entries.len() >= MAX_ENTRIES {
            return Err(ParseError::TooManyEntries);
        }
        parsed.entries.push(Entry {
            line: u32::try_from(index + 1).unwrap_or(u32::MAX),
            label: label.take(),
            text: line.to_owned(),
            target: target_of(line, folder),
        });
    }
    Ok(parsed)
}

/// The label of an `#EXTINF` payload (`<seconds>[ attributes],<label>`): the text after the
/// first comma that is not inside quotes. Empty means no label.
fn extinf_label(info: &str) -> Option<String> {
    let mut quoted = false;
    for (index, character) in info.char_indices() {
        match character {
            '"' => quoted = !quoted,
            ',' if !quoted => {
                let label = one_line(&info[index + 1..]);
                return (!label.is_empty()).then_some(label);
            }
            _ => {}
        }
    }
    None
}

fn target_of(line: &str, folder: &Path) -> Target {
    let lower = line.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Target::Unusable(Unusable::Remote);
    }
    let decoded;
    let mut text = line;
    if lower.starts_with("file:") {
        match file_url_path(&line["file:".len()..]) {
            Some(path) => {
                decoded = path;
                text = &decoded;
            }
            None => return Target::Unusable(Unusable::Url),
        }
    } else if has_scheme(line) {
        return Target::Unusable(Unusable::Url);
    }
    if text.contains('\0') {
        return Target::Unusable(Unusable::Path);
    }
    Target::File(resolve(text, folder))
}

/// Whether `line` starts with a URL scheme (`ftp://…`), as opposed to a drive letter
/// (`C:\…`): a scheme is two or more letters, then `://`.
fn has_scheme(line: &str) -> bool {
    let Some(end) = line.find("://") else {
        return false;
    };
    end >= 2
        && line[..end]
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "+-.".contains(character))
}

/// The path a `file:` URL names (what follows `file:`), percent-decoded. `None` for a host
/// that is not this one, which no path on this machine can name.
fn file_url_path(rest: &str) -> Option<String> {
    let (host, path) = match rest.strip_prefix("//") {
        Some(authority) => match authority.find('/') {
            Some(slash) => (&authority[..slash], &authority[slash..]),
            None => (authority, ""),
        },
        None => ("", rest),
    };
    let path = percent_decode(path);
    if host.is_empty() || host.eq_ignore_ascii_case("localhost") {
        // `/C:/Music/a.flac` is the drive's path; the slash before the letter goes.
        let bytes = path.as_bytes();
        let drive = bytes.len() >= 3
            && bytes[0] == b'/'
            && bytes[1].is_ascii_alphabetic()
            && bytes[2] == b':'
            && bytes.get(3).is_none_or(|next| *next == b'/');
        return Some(if drive { path[1..].to_owned() } else { path });
    }
    // A host is a network share: `\\host\share\file` on Windows, nothing elsewhere.
    cfg!(windows).then(|| format!("//{host}{path}"))
}

/// `%XX` escapes decoded as UTF-8 bytes; a malformed escape stays as written.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let pair = text.get(index + 1..index + 3);
            if let Some(value) = pair.and_then(|pair| u8::from_str_radix(pair, 16).ok()) {
                out.push(value);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The path `text` names, relative paths taken from `folder`, `.` and `..` folded away.
fn resolve(text: &str, folder: &Path) -> PathBuf {
    // A Windows playlist read elsewhere spells folders with backslashes, which are not
    // separators there.
    let text = if cfg!(windows) || text.contains('/') {
        text.to_owned()
    } else {
        text.replace('\\', "/")
    };
    // `join` keeps an absolute path as it is, and gives a rooted Windows path with no
    // drive (`\Music\a.flac`) the playlist folder's drive.
    normalise(&folder.join(PathBuf::from(text)))
}

/// `.` and `..` folded out of `path` without asking the file system. A `..` at the top
/// stays out of the way (it removes nothing).
fn normalise(path: &Path) -> PathBuf {
    let mut parts: Vec<Component<'_>> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(parts.last(), Some(Component::Normal(_))) {
                    parts.pop();
                }
            }
            other => parts.push(other),
        }
    }
    parts.iter().collect()
}

/// A name written on one line: control characters (line breaks too) become spaces, the ends
/// are trimmed.
pub fn one_line(text: &str) -> String {
    text.chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect::<String>()
        .trim()
        .to_owned()
}

/// The playlist's name for a file: its `#PLAYLIST` name, else the file's stem, cut to the
/// longest name a playlist may have (a long name is shortened here, not refused, because
/// the file is someone else's).
pub fn playlist_name(parsed: &Parsed, file: &Path) -> String {
    let stem = file
        .file_stem()
        .map(|stem| one_line(&stem.to_string_lossy()))
        .filter(|stem| !stem.is_empty());
    let name = parsed
        .name
        .clone()
        .or(stem)
        .unwrap_or_else(|| FALLBACK_NAME.to_owned());
    name.chars()
        .take(NAME_MAX_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Why an exported entry has no file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// A TIDAL track: it has no file.
    Streamed,
    /// A track of a source that has no files.
    OtherSource,
    /// A local track whose drive is not connected.
    DriveAway,
    /// A local track whose file is no longer where the library has it.
    Missing,
    /// A local track the library no longer holds.
    NotInLibrary,
    /// A file whose path is not text.
    NotText,
}

impl Why {
    fn text(self) -> &'static str {
        match self {
            Why::Streamed => "TIDAL track, no file",
            Why::OtherSource => "not a local file",
            Why::DriveAway => "its drive was not connected",
            Why::Missing => "the file was not found",
            Why::NotInLibrary => "not in the library",
            Why::NotText => "its path cannot be written",
        }
    }
}

/// Where an exported entry is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// The primary copy's absolute path.
    File(String),
    Comment(Why),
}

/// One entry to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportEntry {
    pub seconds: u32,
    pub artist: String,
    pub title: String,
    pub place: Place,
}

/// The file's text: `#EXTM3U`, `#PLAYLIST`, then the entries.
pub fn render(name: &str, entries: &[ExportEntry]) -> String {
    let mut text = String::from("#EXTM3U\n");
    text.push_str("#PLAYLIST:");
    text.push_str(&one_line(name));
    text.push('\n');
    for entry in entries {
        let label = label_of(&entry.artist, &entry.title);
        match &entry.place {
            Place::File(path) if !path.contains(['\n', '\r']) => {
                // `-1` is the format's "length unknown".
                let seconds = if entry.seconds == 0 {
                    "-1".to_owned()
                } else {
                    entry.seconds.to_string()
                };
                text.push_str(&format!("#EXTINF:{seconds},{label}\n{path}\n"));
            }
            Place::File(_) => text.push_str(&format!("# {label} ({})\n", Why::NotText.text())),
            Place::Comment(why) => text.push_str(&format!("# {label} ({})\n", why.text())),
        }
    }
    text
}

/// `<artist> - <title>` on one line; just the title when there is no artist.
fn label_of(artist: &str, title: &str) -> String {
    let (artist, title) = (one_line(artist), one_line(title));
    if artist.is_empty() {
        title
    } else {
        format!("{artist} - {title}")
    }
}

/// A playlist's name as the stem of a file name: the characters a file name cannot hold
/// become `_`, the ends lose dots and spaces, a name Windows reserves (`CON`, `NUL`, `COM1`
/// …) gets a leading `_`, and the length is cut. Never empty.
pub fn safe_file_name(name: &str) -> String {
    let mut stem: String = name
        .chars()
        .map(|character| {
            if character.is_control() || "<>:\"/\\|?*".contains(character) {
                '_'
            } else {
                character
            }
        })
        .take(FILE_NAME_MAX_CHARS)
        .collect();
    stem = stem
        .trim_matches(|c: char| c == '.' || c.is_whitespace())
        .to_owned();
    if stem.is_empty() {
        return FALLBACK_NAME.to_owned();
    }
    let base = stem
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    let reserved = matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|prefix| {
            base.strip_prefix(prefix)
                .is_some_and(|digit| digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit())
        });
    if reserved {
        stem.insert(0, '_');
    }
    stem
}

/// The suggested file name for a playlist.
pub fn default_file_name(name: &str) -> String {
    format!("{}.m3u8", safe_file_name(name))
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` to `target` atomically: a temp file in the same folder, synced, then
/// renamed over the target. The temp file is removed when anything fails, and `target` is
/// either what it was or the whole new text.
pub fn write_atomic(target: &Path, bytes: &[u8]) -> io::Result<()> {
    let folder = target
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = target
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let mut temp_name = std::ffi::OsString::from(".");
    temp_name.push(name);
    temp_name.push(format!(
        ".{}-{}.oxitide-tmp",
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let temp = folder.join(temp_name);
    let written = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, target)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(r"C:\Lists")
        } else {
            PathBuf::from("/lists")
        }
    }

    fn files(parsed: &Parsed) -> Vec<PathBuf> {
        parsed
            .entries
            .iter()
            .filter_map(|entry| match &entry.target {
                Target::File(path) => Some(path.clone()),
                Target::Unusable(_) => None,
            })
            .collect()
    }

    #[test]
    fn a_byte_order_mark_is_dropped_and_bad_bytes_are_replaced() {
        assert_eq!(decode(b"\xEF\xBB\xBF#EXTM3U"), "#EXTM3U");
        assert_eq!(decode(b"a\xFFb"), "a\u{FFFD}b");
    }

    #[test]
    fn windows_line_ends_and_a_playlist_name_are_read() {
        let text = "#EXTM3U\r\n#PLAYLIST: Road trip \r\n#EXTINF:200,Artist - One\r\nsongs/one.flac\r\n\r\nsongs/two.flac\r\n";
        let parsed = parse(text, &folder()).unwrap();
        assert_eq!(parsed.name.as_deref(), Some("Road trip"));
        assert_eq!(parsed.entries.len(), 2);
        assert_eq!(parsed.entries[0].line, 4);
        assert_eq!(parsed.entries[0].label.as_deref(), Some("Artist - One"));
        assert_eq!(parsed.entries[1].line, 6);
        assert_eq!(parsed.entries[1].label, None, "a label labels one entry");
        assert_eq!(
            files(&parsed),
            [
                folder().join("songs").join("one.flac"),
                folder().join("songs").join("two.flac")
            ]
        );
    }

    #[test]
    fn a_label_does_not_outlive_a_plain_comment_but_survives_a_directive() {
        let text =
            "#EXTINF:1,First\n# a note\nplain.flac\n#EXTINF:2,Second\n#EXTVLCOPT:x=1\nvlc.flac\n";
        let parsed = parse(text, &folder()).unwrap();
        assert_eq!(parsed.entries[0].label, None, "the comment cut it off");
        assert_eq!(parsed.entries[1].label.as_deref(), Some("Second"));
    }

    #[test]
    fn a_label_with_attributes_is_taken_after_the_first_comma_outside_quotes() {
        let text = "#EXTINF:-1 tvg-name=\"a,b\" group=\"x\",The Label, with comma\nsong.flac\n";
        let parsed = parse(text, &folder()).unwrap();
        assert_eq!(
            parsed.entries[0].label.as_deref(),
            Some("The Label, with comma")
        );
        let none = parse("#EXTINF:5\nsong.flac\n#EXTINF:5,\nb.flac\n", &folder()).unwrap();
        assert_eq!(none.entries[0].label, None);
        assert_eq!(none.entries[1].label, None);
    }

    #[test]
    fn relative_paths_fold_dot_segments_and_stay_inside_the_filesystem_root() {
        let parsed = parse("./a.flac\n../b.flac\nx/../../c.flac\n", &folder()).unwrap();
        let paths = files(&parsed);
        assert_eq!(paths[0], folder().join("a.flac"));
        assert_eq!(
            paths[1],
            folder().parent().unwrap().join("b.flac"),
            "one level up from the playlist's folder"
        );
        assert_eq!(paths[2], folder().parent().unwrap().join("c.flac"));
        let top = parse(&format!("{}z.flac", "../".repeat(8)), &folder()).unwrap();
        let Target::File(path) = &top.entries[0].target else {
            panic!("a file");
        };
        assert!(path.ends_with("z.flac") && !path.components().any(|c| c == Component::ParentDir));
    }

    #[test]
    fn an_absolute_path_is_kept() {
        let absolute = if cfg!(windows) {
            r"D:\Music\a.flac"
        } else {
            "/music/a.flac"
        };
        let parsed = parse(absolute, &folder()).unwrap();
        assert_eq!(files(&parsed), [PathBuf::from(absolute)]);
    }

    #[test]
    fn a_file_url_is_decoded() {
        let parsed = parse(
            "file:///C:/My%20Music/caf%C3%A9.flac\nfile://localhost/srv/a%2Bb.flac\nfile:/x/y.flac\n",
            &folder(),
        )
        .unwrap();
        let paths = files(&parsed);
        assert_eq!(paths.len(), 3);
        assert!(
            paths[0].ends_with(Path::new("My Music").join("café.flac")),
            "{:?}",
            paths[0]
        );
        assert!(paths[1].ends_with(Path::new("srv").join("a+b.flac")));
        assert!(paths[2].ends_with(Path::new("x").join("y.flac")));
        // A malformed escape stays as written.
        assert_eq!(percent_decode("a%zzb%4"), "a%zzb%4");
    }

    #[test]
    fn a_url_for_another_host_or_scheme_is_kept_as_unusable() {
        let parsed = parse(
            "http://example.com/a.mp3\nHTTPS://example.com/b.mp3\nftp://h/c.mp3\nfile://nas/share/d.flac\nsmb://h/e\n",
            &folder(),
        )
        .unwrap();
        assert_eq!(parsed.entries.len(), 5);
        let reasons: Vec<_> = parsed
            .entries
            .iter()
            .map(|entry| entry.target.clone())
            .collect();
        assert_eq!(reasons[0], Target::Unusable(Unusable::Remote));
        assert_eq!(reasons[1], Target::Unusable(Unusable::Remote));
        assert_eq!(reasons[2], Target::Unusable(Unusable::Url));
        assert_eq!(reasons[4], Target::Unusable(Unusable::Url));
        if !cfg!(windows) {
            assert_eq!(reasons[3], Target::Unusable(Unusable::Url));
        }
        assert_eq!(parsed.entries[0].text, "http://example.com/a.mp3");
        // A drive letter is not a scheme.
        let drive = parse(r"C:\a.flac", &folder()).unwrap();
        assert!(matches!(drive.entries[0].target, Target::File(_)));
    }

    #[test]
    fn a_path_with_a_nul_is_unusable() {
        let parsed = parse("a\0b.flac\n", &folder()).unwrap();
        assert_eq!(parsed.entries[0].target, Target::Unusable(Unusable::Path));
    }

    #[test]
    fn the_size_and_entry_bounds_refuse_the_file() {
        let at_limit = "a.flac\n".repeat(MAX_ENTRIES);
        assert_eq!(
            parse(&at_limit, &folder()).unwrap().entries.len(),
            MAX_ENTRIES
        );
        let over = "a.flac\n".repeat(MAX_ENTRIES + 1);
        assert_eq!(parse(&over, &folder()), Err(ParseError::TooManyEntries));
        let large = "#".repeat(usize::try_from(MAX_BYTES).unwrap() + 1);
        assert_eq!(parse(&large, &folder()), Err(ParseError::TooLarge));
        assert!(ParseError::TooLarge.message().contains("10 MB"));
        assert!(ParseError::TooManyEntries.message().contains("20000"));
    }

    #[test]
    fn the_name_falls_back_to_the_file_stem_and_is_cut_not_refused() {
        let named = Parsed {
            name: Some("Chosen".to_owned()),
            entries: Vec::new(),
        };
        assert_eq!(playlist_name(&named, Path::new("/x/Mix.m3u8")), "Chosen");
        let plain = Parsed::default();
        assert_eq!(
            playlist_name(&plain, Path::new("/x/Mix tape.m3u8")),
            "Mix tape"
        );
        let long = Parsed {
            name: Some("n".repeat(NAME_MAX_CHARS + 50)),
            entries: Vec::new(),
        };
        assert_eq!(
            playlist_name(&long, Path::new("a.m3u8")).chars().count(),
            NAME_MAX_CHARS
        );
        assert_eq!(playlist_name(&plain, Path::new("")), FALLBACK_NAME);
    }

    fn entry(artist: &str, title: &str, place: Place) -> ExportEntry {
        ExportEntry {
            seconds: 125,
            artist: artist.to_owned(),
            title: title.to_owned(),
            place,
        }
    }

    #[test]
    fn a_playlist_is_written_with_paths_and_comments() {
        let text = render(
            "Mix",
            &[
                entry("A", "One", Place::File("C:\\Music\\one.flac".to_owned())),
                entry("B", "Two", Place::Comment(Why::Streamed)),
                ExportEntry {
                    seconds: 0,
                    ..entry("", "Three", Place::File("/m/three.mp3".to_owned()))
                },
            ],
        );
        assert_eq!(
            text,
            "#EXTM3U\n#PLAYLIST:Mix\n#EXTINF:125,A - One\nC:\\Music\\one.flac\n# B - Two (TIDAL track, no file)\n#EXTINF:-1,Three\n/m/three.mp3\n"
        );
    }

    #[test]
    fn a_line_break_in_a_tag_cannot_start_a_new_line() {
        let text = render(
            "evil\nname",
            &[entry(
                "a\r\nb",
                "t\n/etc/passwd",
                Place::File("/m/x.flac".to_owned()),
            )],
        );
        assert_eq!(text.lines().count(), 4, "{text}");
        assert!(text.contains("#PLAYLIST:evil name\n"));
        assert!(text.contains("#EXTINF:125,a  b - t /etc/passwd\n"));
        // A path with a line break is written as a comment, never as a line of its own.
        let broken = render(
            "n",
            &[entry("a", "t", Place::File("/m/x\n/etc/y".to_owned()))],
        );
        assert!(!broken.contains("/etc/y"), "{broken}");
        assert!(broken.contains("# a - t (its path cannot be written)\n"));
    }

    #[test]
    fn what_is_written_reads_back() {
        let paths: Vec<String> = (0..3)
            .map(|n| folder().join(format!("t{n}.flac")).display().to_string())
            .collect();
        let entries: Vec<ExportEntry> = paths
            .iter()
            .map(|path| entry("Ar", "Ti", Place::File(path.clone())))
            .chain([entry("Ar", "Skipped", Place::Comment(Why::DriveAway))])
            .collect();
        let parsed = parse(&render("Round", &entries), &folder()).unwrap();
        assert_eq!(parsed.name.as_deref(), Some("Round"));
        assert_eq!(parsed.entries.len(), 3, "the comment is not an entry");
        assert_eq!(
            files(&parsed),
            paths.iter().map(PathBuf::from).collect::<Vec<_>>()
        );
        assert_eq!(parsed.entries[0].label.as_deref(), Some("Ar - Ti"));
    }

    #[test]
    fn file_names_hold_nothing_a_file_system_refuses() {
        assert_eq!(safe_file_name("AC/DC: Live?"), "AC_DC_ Live_");
        assert_eq!(safe_file_name("  .. spaced out ..  "), "spaced out");
        assert_eq!(safe_file_name("CON"), "_CON");
        assert_eq!(safe_file_name("nul.txt"), "_nul.txt");
        assert_eq!(safe_file_name("com3"), "_com3");
        assert_eq!(safe_file_name("comma"), "comma");
        assert_eq!(safe_file_name("???"), "___");
        assert_eq!(safe_file_name("  "), FALLBACK_NAME);
        assert_eq!(safe_file_name("..."), FALLBACK_NAME);
        assert_eq!(
            safe_file_name(&"x".repeat(300)).chars().count(),
            FILE_NAME_MAX_CHARS
        );
        assert_eq!(default_file_name("Mix: 1"), "Mix_ 1.m3u8");
        assert_eq!(safe_file_name("a\tb\u{7}"), "a_b_");
    }

    #[test]
    fn an_atomic_write_replaces_the_file_and_leaves_no_temp_file() {
        let dir = std::env::temp_dir().join(format!("oxitide-m3u8-write-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("out.m3u8");
        fs::write(&target, b"old").unwrap();
        write_atomic(&target, b"#EXTM3U\n").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"#EXTM3U\n");
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, [std::ffi::OsString::from("out.m3u8")]);

        // A target whose folder is not there fails, and leaves nothing behind.
        let missing = dir.join("nowhere").join("out.m3u8");
        assert!(write_atomic(&missing, b"x").is_err());
        // A target that is a folder cannot be replaced; the old one stays and no temp
        // file is left.
        let folder_target = dir.join("is-a-folder");
        fs::create_dir(&folder_target).unwrap();
        assert!(write_atomic(&folder_target, b"x").is_err());
        assert!(folder_target.is_dir());
        let leftovers = fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".oxitide-tmp")
            })
            .count();
        assert_eq!(leftovers, 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
