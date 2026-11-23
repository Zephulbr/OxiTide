//! ID3v2 editing at the frame level (V2-D39 "Formats").
//!
//! `lofty` writes an ID3v2.3 tag by discarding every frame ID3v2.3 does not
//! define (`TSOP`, `TSOA`, `TSOT`, `TDTG`, `TMOO`, ...), and iTunes and most
//! taggers write several of those into v2.3 files. A title edit must not cost
//! the user their sort order, so the ID3v2 tag of an MP3 is edited here: the
//! frames of the file are read as raw bytes, only the frames of the edited
//! fields are replaced, and every other frame is written back byte for byte
//! (its flags and body untouched). `lofty` still reads the result back to
//! verify it, and still writes the ID3v1 tag, which is a fixed 128-byte record.
//!
//! What this module keeps and what it drops:
//!
//! - The version of an existing tag is kept (2.3 or 2.4); a file with no ID3v2
//!   tag gets 2.3 with UTF-16 text. ID3v2.2 is refused: converting it would
//!   break "files are never converted".
//! - A tag-level unsynchronisation flag is refused (frame sizes would not be
//!   the sizes on disk). The extended header and the footer are dropped, since
//!   their CRC would no longer match the edited tag; padding is rewritten.
//! - A frame whose size field is out of bounds, or bytes after the frames that
//!   are not padding, make the tag "damaged" and the file is refused.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};

use lofty::tag::items::Timestamp;

use super::change::{merge_position, Cover, Edit, Plan, PositionFields};
use super::{TagProblem, WriteError};

/// Zero bytes written after the frames, so the next edit can often grow in
/// place.
const PADDING: usize = 1024;

/// One frame as stored: the identifier, both flag bytes and the body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Frame {
    pub id: [u8; 4],
    pub flags: [u8; 2],
    pub body: Vec<u8>,
}

/// The ID3v2 tag at the start of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Head {
    /// 3 or 4.
    pub version: u8,
    pub frames: Vec<Frame>,
    /// How many bytes the tag occupies in the file (header, frames, padding,
    /// footer); zero for a tag that does not exist yet.
    pub old_len: u64,
}

impl Head {
    fn empty() -> Self {
        Self {
            version: 3,
            frames: Vec::new(),
            old_len: 0,
        }
    }
}

fn unsupported(problem: TagProblem) -> WriteError {
    WriteError::UnsupportedTag(problem)
}

fn syncsafe(bytes: &[u8]) -> Option<u32> {
    let [a, b, c, d] = bytes else {
        return None;
    };
    if bytes.iter().any(|byte| byte & 0x80 != 0) {
        return None;
    }
    Some((u32::from(*a) << 21) | (u32::from(*b) << 14) | (u32::from(*c) << 7) | u32::from(*d))
}

fn to_syncsafe(value: u32) -> [u8; 4] {
    [
        ((value >> 21) & 0x7f) as u8,
        ((value >> 14) & 0x7f) as u8,
        ((value >> 7) & 0x7f) as u8,
        (value & 0x7f) as u8,
    ]
}

/// Reads the ID3v2 tag at the start of `file`; `None` when the file has none.
pub(super) fn read_head(file: &mut File) -> Result<Option<Head>, WriteError> {
    let length = file.metadata().map_err(WriteError::edit)?.len();
    file.seek(SeekFrom::Start(0)).map_err(WriteError::edit)?;
    let mut header = [0u8; 10];
    let mut filled = 0;
    while filled < header.len() {
        match file.read(&mut header[filled..]) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) => return Err(WriteError::edit(error)),
        }
    }
    if filled < header.len() || &header[..3] != b"ID3" {
        return Ok(None);
    }
    let version = header[3];
    match version {
        3 | 4 => {}
        2 => return Err(unsupported(TagProblem::Id3v22)),
        _ => return Err(unsupported(TagProblem::Id3v2UnknownVersion)),
    }
    let flags = header[5];
    if flags & 0x80 != 0 {
        return Err(unsupported(TagProblem::Id3v2Unsynchronised));
    }
    let size = syncsafe(&header[6..10]).ok_or_else(|| unsupported(TagProblem::Id3v2Damaged))?;
    let footer = version == 4 && flags & 0x10 != 0;
    let old_len = 10 + u64::from(size) + if footer { 10 } else { 0 };
    if old_len > length {
        return Err(unsupported(TagProblem::Id3v2Damaged));
    }
    let mut body = vec![0u8; size as usize];
    file.read_exact(&mut body).map_err(WriteError::edit)?;

    let mut position = 0usize;
    if flags & 0x40 != 0 {
        // The extended header: its size field excludes itself in v2.3 and
        // includes itself in v2.4.
        let damaged = || unsupported(TagProblem::Id3v2Damaged);
        let size_field = body.get(..4).ok_or_else(damaged)?;
        let skip = if version == 3 {
            u32::from_be_bytes([size_field[0], size_field[1], size_field[2], size_field[3]])
                as usize
                + 4
        } else {
            syncsafe(size_field).ok_or_else(damaged)? as usize
        };
        if skip > body.len() {
            return Err(damaged());
        }
        position = skip;
    }

    let mut frames = Vec::new();
    while position + 10 <= body.len() && body[position] != 0 {
        let id = [
            body[position],
            body[position + 1],
            body[position + 2],
            body[position + 3],
        ];
        if !id
            .iter()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
        {
            return Err(unsupported(TagProblem::Id3v2Damaged));
        }
        let size_bytes = &body[position + 4..position + 8];
        let frame_size = if version == 3 {
            u32::from_be_bytes([size_bytes[0], size_bytes[1], size_bytes[2], size_bytes[3]])
        } else {
            syncsafe(size_bytes).ok_or_else(|| unsupported(TagProblem::Id3v2Damaged))?
        } as usize;
        let end = position
            .checked_add(10 + frame_size)
            .filter(|end| *end <= body.len())
            .ok_or_else(|| unsupported(TagProblem::Id3v2Damaged))?;
        frames.push(Frame {
            id,
            flags: [body[position + 8], body[position + 9]],
            body: body[position + 10..end].to_vec(),
        });
        position = end;
    }
    if body[position..].iter().any(|byte| *byte != 0) {
        return Err(unsupported(TagProblem::Id3v2Damaged));
    }
    Ok(Some(Head {
        version,
        frames,
        old_len,
    }))
}

/// The bytes of a tag: header, frames and padding. No flags are set.
pub(super) fn serialize(version: u8, frames: &[Frame]) -> Result<Vec<u8>, WriteError> {
    let mut content = Vec::new();
    for frame in frames {
        content.extend_from_slice(&frame.id);
        let size = u32::try_from(frame.body.len())
            .ok()
            .filter(|size| version == 3 || *size < (1 << 28))
            .ok_or_else(|| unsupported(TagProblem::Id3v2TooLarge))?;
        if version == 3 {
            content.extend_from_slice(&size.to_be_bytes());
        } else {
            content.extend_from_slice(&to_syncsafe(size));
        }
        content.extend_from_slice(&frame.flags);
        content.extend_from_slice(&frame.body);
    }
    let total = u32::try_from(content.len() + PADDING)
        .ok()
        .filter(|total| *total < (1 << 28))
        .ok_or_else(|| unsupported(TagProblem::Id3v2TooLarge))?;
    let mut out = Vec::with_capacity(10 + content.len() + PADDING);
    out.extend_from_slice(b"ID3");
    out.extend_from_slice(&[version, 0, 0]);
    out.extend_from_slice(&to_syncsafe(total));
    out.extend_from_slice(&content);
    out.resize(out.len() + PADDING, 0);
    Ok(out)
}

/// Replaces the first `old_len` bytes of `file` with `head` (an empty
/// `old_len` inserts), keeping everything after them, and truncates to fit.
///
/// The audio (and any ID3v1 or APE tag after it) is held in memory while it
/// moves; this runs on the temporary copy only.
pub(super) fn splice_head(file: &mut File, old_len: u64, head: &[u8]) -> Result<(), WriteError> {
    file.seek(SeekFrom::Start(old_len))
        .map_err(WriteError::edit)?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail).map_err(WriteError::edit)?;
    file.seek(SeekFrom::Start(0)).map_err(WriteError::edit)?;
    file.write_all(head).map_err(WriteError::edit)?;
    file.write_all(&tail).map_err(WriteError::edit)?;
    let end = file.stream_position().map_err(WriteError::edit)?;
    file.set_len(end).map_err(WriteError::edit)?;
    Ok(())
}

// ---------------------------------------------------------------- encoding

fn utf16_with_bom(text: &str) -> Vec<u8> {
    let mut out = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

/// A text frame: UTF-16 for ID3v2.3, UTF-8 for ID3v2.4. Several values are
/// joined with `"; "` in v2.3 and separated by NUL in v2.4.
fn text_frame(version: u8, id: &[u8; 4], values: &[String]) -> Frame {
    let body = if version == 3 {
        let mut body = vec![1];
        body.extend(utf16_with_bom(&values.join("; ")));
        body
    } else {
        let mut body = vec![3];
        body.extend_from_slice(values.join("\0").as_bytes());
        body
    };
    Frame {
        id: *id,
        flags: [0, 0],
        body,
    }
}

fn comment_frame(version: u8, language: [u8; 3], text: &str) -> Frame {
    let mut body;
    if version == 3 {
        body = vec![1];
        body.extend_from_slice(&language);
        // An empty content descriptor: a byte order mark and the terminator.
        body.extend_from_slice(&[0xFF, 0xFE, 0, 0]);
        body.extend(utf16_with_bom(text));
    } else {
        body = vec![3];
        body.extend_from_slice(&language);
        body.push(0);
        body.extend_from_slice(text.as_bytes());
    }
    Frame {
        id: *b"COMM",
        flags: [0, 0],
        body,
    }
}

fn picture_frame(cover: &Cover) -> Frame {
    let mime = cover
        .picture
        .mime_type()
        .map_or("image/jpeg", |m| m.as_str());
    let mut body = vec![0];
    body.extend_from_slice(mime.as_bytes());
    body.push(0);
    // Picture type 3 (front cover), then an empty description.
    body.extend_from_slice(&[3, 0]);
    body.extend_from_slice(&cover.data);
    Frame {
        id: *b"APIC",
        flags: [0, 0],
        body,
    }
}

// ---------------------------------------------------------------- decoding

/// Whether a frame's body can be read as it is stored.
fn inspectable(version: u8, flags: [u8; 2]) -> bool {
    if version == 3 {
        flags[1] & 0xE0 == 0
    } else {
        flags[1] & 0x4F == 0
    }
}

/// The first string of a text frame body.
fn first_text(body: &[u8]) -> Option<String> {
    let (&encoding, rest) = body.split_first()?;
    match encoding {
        0 => Some(
            rest.iter()
                .take_while(|byte| **byte != 0)
                .map(|byte| char::from(*byte))
                .collect(),
        ),
        3 => {
            let end = rest
                .iter()
                .position(|byte| *byte == 0)
                .unwrap_or(rest.len());
            String::from_utf8(rest[..end].to_vec()).ok()
        }
        1 | 2 => {
            let (little, rest) = match rest {
                [0xFF, 0xFE, rest @ ..] => (true, rest),
                [0xFE, 0xFF, rest @ ..] => (false, rest),
                rest => (encoding == 1, rest),
            };
            let units: Vec<u16> = rest
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| {
                    if little {
                        u16::from_le_bytes(*pair)
                    } else {
                        u16::from_be_bytes(*pair)
                    }
                })
                .take_while(|unit| *unit != 0)
                .collect();
            String::from_utf16(&units).ok()
        }
        _ => None,
    }
}

/// The (number, total) of a `TRCK` or `TPOS` frame, as in `3/12`.
fn position_of(head: &Head, id: &[u8; 4]) -> (Option<u32>, Option<u32>) {
    let Some(frame) = head
        .frames
        .iter()
        .find(|frame| &frame.id == id && inspectable(head.version, frame.flags))
    else {
        return (None, None);
    };
    let Some(text) = first_text(&frame.body) else {
        return (None, None);
    };
    match text.split_once('/') {
        Some((number, total)) => (number.trim().parse().ok(), total.trim().parse().ok()),
        None => (text.trim().parse().ok(), None),
    }
}

/// A `COMM` frame with an empty content descriptor: the file's comment.
fn is_plain_comment(frame: &Frame, version: u8) -> bool {
    if &frame.id != b"COMM" || !inspectable(version, frame.flags) || frame.body.len() < 5 {
        return false;
    }
    let descriptor = &frame.body[4..];
    match frame.body[0] {
        0 | 3 => descriptor[0] == 0,
        1 => matches!(
            descriptor,
            [0xFF, 0xFE, 0, 0, ..] | [0xFE, 0xFF, 0, 0, ..] | [0, 0, ..]
        ),
        2 => descriptor.starts_with(&[0, 0]),
        _ => false,
    }
}

/// The picture type byte of an `APIC` frame.
fn picture_type(frame: &Frame, version: u8) -> Option<u8> {
    if &frame.id != b"APIC" || !inspectable(version, frame.flags) {
        return None;
    }
    let after_encoding = frame.body.get(1..)?;
    let end = after_encoding.iter().position(|byte| *byte == 0)?;
    after_encoding.get(end + 1).copied()
}

// ----------------------------------------------------------------- editing

/// Removes every frame matching `matches` and puts `new` where the first one
/// was (at the end when none matched).
fn replace(frames: &mut Vec<Frame>, matches: impl Fn(&Frame) -> bool, new: Vec<Frame>) {
    let first = frames.iter().position(&matches);
    frames.retain(|frame| !matches(frame));
    let at = first.map_or(frames.len(), |index| index.min(frames.len()));
    frames.splice(at..at, new);
}

fn by_ids(ids: &'static [&'static [u8; 4]]) -> impl Fn(&Frame) -> bool {
    move |frame| ids.iter().any(|id| **id == frame.id)
}

fn text_edit(head: &mut Head, id: &'static [u8; 4], edit: &Edit<String>) {
    let new = match edit {
        Edit::Set(value) => vec![text_frame(head.version, id, std::slice::from_ref(value))],
        Edit::Clear => Vec::new(),
    };
    replace(&mut head.frames, by_ids_one(id), new);
}

fn list_edit(head: &mut Head, id: &'static [u8; 4], edit: &Edit<Vec<String>>) {
    let new = match edit {
        Edit::Set(values) => vec![text_frame(head.version, id, values)],
        Edit::Clear => Vec::new(),
    };
    replace(&mut head.frames, by_ids_one(id), new);
}

fn by_ids_one(id: &'static [u8; 4]) -> impl Fn(&Frame) -> bool {
    move |frame| &frame.id == id
}

fn position_edit(
    head: &mut Head,
    id: &'static [u8; 4],
    fields: PositionFields<'_>,
) -> Result<(), WriteError> {
    if fields.number.is_none() && fields.total.is_none() {
        return Ok(());
    }
    let current = position_of(head, id);
    let (number, total) = merge_position(current, &fields)?;
    let text = match (number, total) {
        (Some(number), Some(total)) => Some(format!("{number}/{total}")),
        (Some(number), None) => Some(number.to_string()),
        _ => None,
    };
    let new = text
        .map(|text| vec![text_frame(head.version, id, &[text])])
        .unwrap_or_default();
    replace(&mut head.frames, by_ids_one(id), new);
    Ok(())
}

fn date_edit(head: &mut Head, edit: &Edit<Timestamp>) {
    const V3: &[&[u8; 4]] = &[b"TYER", b"TDAT", b"TIME", b"TDRC"];
    const V4: &[&[u8; 4]] = &[b"TDRC", b"TYER", b"TDAT", b"TIME"];
    let version = head.version;
    let mut new = Vec::new();
    if let Edit::Set(timestamp) = edit {
        if version == 3 {
            new.push(text_frame(3, b"TYER", &[timestamp.year.to_string()]));
            if let (Some(month), Some(day)) = (timestamp.month, timestamp.day) {
                new.push(text_frame(3, b"TDAT", &[format!("{day:02}{month:02}")]));
            }
        } else {
            new.push(text_frame(4, b"TDRC", &[timestamp.to_string()]));
        }
    }
    replace(
        &mut head.frames,
        by_ids(if version == 3 { V3 } else { V4 }),
        new,
    );
}

fn comment_edit(head: &mut Head, edit: &Edit<String>) {
    let version = head.version;
    let language = head
        .frames
        .iter()
        .find(|frame| is_plain_comment(frame, version))
        .map_or(*b"eng", |frame| {
            [frame.body[1], frame.body[2], frame.body[3]]
        });
    let new = match edit {
        Edit::Set(text) => vec![comment_frame(version, language, text)],
        Edit::Clear => Vec::new(),
    };
    replace(
        &mut head.frames,
        |frame| is_plain_comment(frame, version),
        new,
    );
}

fn cover_edit(head: &mut Head, edit: &Edit<Cover>) {
    let version = head.version;
    match edit {
        Edit::Clear => head.frames.retain(|frame| &frame.id != b"APIC"),
        Edit::Set(cover) => replace(
            &mut head.frames,
            |frame| picture_type(frame, version) == Some(3),
            vec![picture_frame(cover)],
        ),
    }
}

/// Applies a plan to the frames of a tag.
pub(super) fn edit(head: &mut Head, plan: &Plan) -> Result<(), WriteError> {
    if let Some(edit) = &plan.title {
        text_edit(head, b"TIT2", edit);
    }
    if let Some(edit) = &plan.artists {
        list_edit(head, b"TPE1", edit);
    }
    if let Some(edit) = &plan.album {
        text_edit(head, b"TALB", edit);
    }
    if let Some(edit) = &plan.album_artist {
        text_edit(head, b"TPE2", edit);
    }
    if plan.touches_track() {
        position_edit(
            head,
            b"TRCK",
            PositionFields::track(plan.track_number.as_ref(), plan.track_total.as_ref()),
        )?;
    }
    if plan.touches_disc() {
        position_edit(
            head,
            b"TPOS",
            PositionFields::disc(plan.disc_number.as_ref(), plan.disc_total.as_ref()),
        )?;
    }
    if let Some(edit) = &plan.date {
        date_edit(head, edit);
    }
    if let Some(edit) = &plan.genres {
        list_edit(head, b"TCON", edit);
    }
    if let Some(edit) = &plan.composer {
        text_edit(head, b"TCOM", edit);
    }
    if let Some(edit) = &plan.compilation {
        let flag = match edit {
            Edit::Set(true) => Edit::Set("1".to_owned()),
            Edit::Set(false) | Edit::Clear => Edit::Clear,
        };
        text_edit(head, b"TCMP", &flag);
    }
    if let Some(edit) = &plan.comment {
        comment_edit(head, edit);
    }
    if let Some(edit) = &plan.cover {
        cover_edit(head, edit);
    }
    Ok(())
}

/// The tag a file will have after an edit, and the bytes to write for it.
pub(super) fn plan_head(
    existing: Option<Head>,
    plan: &Plan,
) -> Result<(Head, Vec<u8>), WriteError> {
    let mut head = existing.unwrap_or_else(Head::empty);
    edit(&mut head, plan)?;
    let bytes = serialize(head.version, &head.frames)?;
    Ok((head, bytes))
}

/// Whether a file ends with an ID3v1 tag.
pub(super) fn has_id3v1(file: &mut File) -> std::io::Result<bool> {
    let length = file.metadata()?.len();
    if length < 128 {
        return Ok(false);
    }
    file.seek(SeekFrom::Start(length - 128))?;
    let mut tag = [0u8; 3];
    file.read_exact(&mut tag)?;
    Ok(&tag == b"TAG")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(id: &[u8; 4], body: &[u8]) -> Frame {
        Frame {
            id: *id,
            flags: [0, 0],
            body: body.to_vec(),
        }
    }

    #[test]
    fn utf16_text_decodes_with_either_byte_order() {
        let le = [1, 0xFF, 0xFE, b'3', 0, b'/', 0, b'9', 0];
        let be = [1, 0xFE, 0xFF, 0, b'3', 0, b'/', 0, b'9'];
        assert_eq!(first_text(&le).as_deref(), Some("3/9"));
        assert_eq!(first_text(&be).as_deref(), Some("3/9"));
        assert_eq!(first_text(&[0, b'a', b'b', 0, b'c']).as_deref(), Some("ab"));
        assert_eq!(first_text(&[3, 0xC3, 0xA9]).as_deref(), Some("\u{e9}"));
        assert_eq!(first_text(&[9, b'a']), None);
    }

    #[test]
    fn a_plain_comment_has_an_empty_descriptor() {
        let plain_latin = frame(b"COMM", &[0, b'e', b'n', b'g', 0, b'h', b'i']);
        let described = frame(b"COMM", &[0, b'e', b'n', b'g', b'i', 0, b'x']);
        let plain_utf16 = comment_frame(3, *b"eng", "hi");
        assert!(is_plain_comment(&plain_latin, 3));
        assert!(!is_plain_comment(&described, 3));
        assert!(is_plain_comment(&plain_utf16, 3));
        assert!(is_plain_comment(&comment_frame(4, *b"eng", "hi"), 4));
        assert!(!is_plain_comment(&frame(b"TIT2", &[0, 0, 0, 0, 0, 0]), 3));
    }

    #[test]
    fn the_picture_type_is_read_after_the_mime_type() {
        let mut body = vec![0];
        body.extend_from_slice(b"image/png\0");
        body.extend_from_slice(&[4, 0, 1, 2]);
        assert_eq!(picture_type(&frame(b"APIC", &body), 3), Some(4));
        assert_eq!(picture_type(&frame(b"APIC", &[0, b'x']), 3), None);
    }

    #[test]
    fn replacing_keeps_the_position_of_the_first_match() {
        let mut frames = vec![
            frame(b"AAAA", b"1"),
            frame(b"TIT2", b"2"),
            frame(b"BBBB", b"3"),
            frame(b"TIT2", b"4"),
        ];
        replace(
            &mut frames,
            by_ids_one(b"TIT2"),
            vec![frame(b"TIT2", b"new")],
        );
        let ids: Vec<_> = frames.iter().map(|f| (f.id, f.body.clone())).collect();
        assert_eq!(
            ids,
            vec![
                (*b"AAAA", b"1".to_vec()),
                (*b"TIT2", b"new".to_vec()),
                (*b"BBBB", b"3".to_vec())
            ]
        );
        replace(&mut frames, by_ids_one(b"TALB"), vec![frame(b"TALB", b"x")]);
        assert_eq!(frames.last().map(|f| f.id), Some(*b"TALB"));
    }

    #[test]
    fn serialised_frames_parse_back_in_both_versions() {
        for version in [3, 4] {
            let frames = vec![
                text_frame(version, b"TIT2", &["Titl\u{e9} \u{2605}".to_owned()]),
                frame(b"XYZ1", b"unknown bytes"),
                text_frame(version, b"TPE1", &["A".to_owned(), "B".to_owned()]),
            ];
            let bytes = serialize(version, &frames).unwrap();
            let dir = std::env::temp_dir()
                .join(format!("oxitide-id3-raw-{}-{version}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("raw.bin");
            let mut content = bytes.clone();
            content.extend_from_slice(b"AUDIO");
            std::fs::write(&path, &content).unwrap();
            let mut file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&path)
                .unwrap();
            let head = read_head(&mut file).unwrap().unwrap();
            assert_eq!(head.version, version);
            assert_eq!(head.frames, frames);
            assert_eq!(head.old_len, bytes.len() as u64);

            // Growing and shrinking the tag keeps what follows it.
            let bigger = serialize(version, &[frame(b"XYZ1", &vec![7u8; 3000])]).unwrap();
            splice_head(&mut file, head.old_len, &bigger).unwrap();
            let after = std::fs::read(&path).unwrap();
            assert_eq!(after.len(), bigger.len() + 5);
            assert!(after.ends_with(b"AUDIO"));
            let smaller = serialize(version, &[]).unwrap();
            splice_head(&mut file, bigger.len() as u64, &smaller).unwrap();
            let after = std::fs::read(&path).unwrap();
            assert_eq!(after.len(), smaller.len() + 5);
            assert!(after.ends_with(b"AUDIO"));
            drop(file);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn a_file_without_a_tag_has_no_head() {
        let dir = std::env::temp_dir().join(format!("oxitide-id3-none-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("none.bin");
        std::fs::write(&path, b"\xFF\xFB\x90\x00 audio").unwrap();
        let mut file = File::open(&path).unwrap();
        assert_eq!(read_head(&mut file).unwrap(), None);
        drop(file);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
