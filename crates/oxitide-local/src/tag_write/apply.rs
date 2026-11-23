//! Writing the tag of a file in place, per format (V2-D33 step 3, V2-D39
//! "Formats"). This only ever runs on the temporary copy.
//!
//! - **FLAC and Ogg Vorbis:** the Vorbis comments are edited as the key/value
//!   list they are, so every key the editor does not own stays as it is, and a
//!   multi-value is a repeated key. The other FLAC blocks (padding, seek table,
//!   application blocks) are left to `lofty`'s writer, which keeps them.
//! - **M4A:** the `ilst` atoms are edited through `lofty`'s native type, which
//!   keeps free-form and unknown atoms.
//! - **MP3:** the ID3v2 tag is edited as raw frames ([`super::id3v2`]); an
//!   ID3v1 tag that exists is updated through `lofty` and never added.

use std::fs::File;
use std::io::{Seek, SeekFrom};

use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::{AudioFile, FileType};
use lofty::flac::FlacFile;
use lofty::id3::v1::Id3v1Tag;
use lofty::mp4::{Atom, AtomData, AtomIdent, Ilst, Mp4File};
use lofty::mpeg::MpegFile;
use lofty::ogg::tag::VorbisComments;
use lofty::ogg::{OggPictureStorage, VorbisFile};
use lofty::picture::PictureType;
use lofty::tag::{Accessor, TagExt};

use super::change::{merge_position, Cover, Edit, Plan, PositionFields};
use super::id3v2::{self, Head};
use super::{TagProblem, WriteError, WrittenFormat};

/// What the edit leaves for the verify step to check beyond the generic read.
pub(super) struct Edited {
    pub format: WrittenFormat,
    /// For an MP3, the ID3v2 tag the file must now hold.
    pub id3v2: Option<Head>,
}

fn format_error(error: impl std::fmt::Display) -> WriteError {
    WriteError::Format(error.to_string())
}

/// The file types the editor writes.
pub(super) fn writable_type(file_type: Option<FileType>) -> Option<FileType> {
    file_type.filter(|file_type| {
        matches!(
            file_type,
            FileType::Flac | FileType::Mpeg | FileType::Mp4 | FileType::Vorbis
        )
    })
}

/// Edits the copy at `file` as `file_type`.
pub(super) fn edit_copy(
    file: &mut File,
    file_type: FileType,
    plan: &Plan,
) -> Result<Edited, WriteError> {
    match file_type {
        FileType::Flac => edit_flac(file, plan),
        FileType::Vorbis => edit_ogg(file, plan),
        FileType::Mp4 => edit_mp4(file, plan),
        FileType::Mpeg => edit_mp3(file, plan),
        _ => Err(WriteError::UnsupportedFormat),
    }
}

fn rewind(file: &mut File) -> Result<(), WriteError> {
    file.seek(SeekFrom::Start(0)).map_err(WriteError::edit)?;
    Ok(())
}

fn vorbis_parse_options() -> ParseOptions {
    // Keep `TRACKNUMBER=3/12` as written: the editor merges the pair itself.
    let mut options = ParseOptions::new();
    options.implicit_conversions(false);
    options
}

// ------------------------------------------------------------------ Vorbis

fn vorbis_text(comments: &mut VorbisComments, key: &str, edit: &Edit<String>) {
    comments.remove(key).for_each(drop);
    if let Edit::Set(value) = edit {
        comments.push(key.to_owned(), value.clone());
    }
}

fn vorbis_list(comments: &mut VorbisComments, key: &str, edit: &Edit<Vec<String>>) {
    comments.remove(key).for_each(drop);
    if let Edit::Set(values) = edit {
        for value in values {
            comments.push(key.to_owned(), value.clone());
        }
    }
}

fn vorbis_position(
    comments: &mut VorbisComments,
    keys: &PositionKeys,
    fields: PositionFields<'_>,
) -> Result<(), WriteError> {
    if fields.number.is_none() && fields.total.is_none() {
        return Ok(());
    }
    let current = crate::tags::position_pair(comments, keys.number, keys.totals);
    let (number, total) = merge_position(current, &fields)?;
    comments.remove(keys.number).for_each(drop);
    for key in keys.totals {
        comments.remove(key).for_each(drop);
    }
    if let Some(number) = number {
        comments.push(keys.number.to_owned(), number.to_string());
    }
    if let Some(total) = total {
        comments.push(keys.totals[0].to_owned(), total.to_string());
    }
    Ok(())
}

struct PositionKeys {
    number: &'static str,
    totals: &'static [&'static str],
}

const TRACK_KEYS: PositionKeys = PositionKeys {
    number: "TRACKNUMBER",
    totals: &["TRACKTOTAL", "TOTALTRACKS"],
};
const DISC_KEYS: PositionKeys = PositionKeys {
    number: "DISCNUMBER",
    totals: &["DISCTOTAL", "TOTALDISCS"],
};

fn edit_vorbis_comments(comments: &mut VorbisComments, plan: &Plan) -> Result<(), WriteError> {
    if let Some(edit) = &plan.title {
        vorbis_text(comments, "TITLE", edit);
    }
    if let Some(edit) = &plan.artists {
        vorbis_list(comments, "ARTIST", edit);
    }
    if let Some(edit) = &plan.album {
        vorbis_text(comments, "ALBUM", edit);
    }
    if let Some(edit) = &plan.album_artist {
        vorbis_text(comments, "ALBUMARTIST", edit);
    }
    if plan.touches_track() {
        vorbis_position(
            comments,
            &TRACK_KEYS,
            PositionFields::track(plan.track_number.as_ref(), plan.track_total.as_ref()),
        )?;
    }
    if plan.touches_disc() {
        vorbis_position(
            comments,
            &DISC_KEYS,
            PositionFields::disc(plan.disc_number.as_ref(), plan.disc_total.as_ref()),
        )?;
    }
    if let Some(edit) = &plan.date {
        // `YEAR` is not a standard key but appears in the wild; the reader
        // would fall back to it, so it goes with `DATE`.
        comments.remove("DATE").for_each(drop);
        comments.remove("YEAR").for_each(drop);
        if let Edit::Set(timestamp) = edit {
            comments.push("DATE".to_owned(), timestamp.to_string());
        }
    }
    if let Some(edit) = &plan.genres {
        vorbis_list(comments, "GENRE", edit);
    }
    if let Some(edit) = &plan.composer {
        vorbis_text(comments, "COMPOSER", edit);
    }
    if let Some(edit) = &plan.compilation {
        comments.remove("COMPILATION").for_each(drop);
        if matches!(edit, Edit::Set(true)) {
            comments.push("COMPILATION".to_owned(), "1".to_owned());
        }
    }
    if let Some(edit) = &plan.comment {
        vorbis_text(comments, "COMMENT", edit);
    }
    Ok(())
}

fn edit_pictures<S: OggPictureStorage>(
    storage: &mut S,
    edit: &Edit<Cover>,
) -> Result<(), WriteError> {
    match edit {
        Edit::Clear => {
            storage.remove_pictures();
        }
        Edit::Set(cover) => {
            storage.remove_picture_type(PictureType::CoverFront);
            storage
                .insert_picture(cover.picture.clone(), None)
                .map_err(format_error)?;
        }
    }
    Ok(())
}

fn edit_flac(file: &mut File, plan: &Plan) -> Result<Edited, WriteError> {
    rewind(file)?;
    let mut flac = FlacFile::read_from(file, vorbis_parse_options()).map_err(format_error)?;
    if flac.id3v2().is_some() {
        // `lofty` would write that tag again as ID3v2.4.
        return Err(WriteError::UnsupportedTag(TagProblem::FlacId3v2));
    }
    if flac.vorbis_comments().is_none() {
        flac.set_vorbis_comments(VorbisComments::default());
    }
    if let Some(comments) = flac.vorbis_comments_mut() {
        edit_vorbis_comments(comments, plan)?;
    }
    if let Some(edit) = &plan.cover {
        edit_pictures(&mut flac, edit)?;
        // Pictures inside the comment block are moved out on read, but a
        // cleared cover must not leave one behind.
        if matches!(edit, Edit::Clear) {
            if let Some(comments) = flac.vorbis_comments_mut() {
                comments.remove_pictures();
            }
        }
    }
    rewind(file)?;
    flac.save_to(file, WriteOptions::default())
        .map_err(format_error)?;
    Ok(Edited {
        format: WrittenFormat::Flac,
        id3v2: None,
    })
}

fn edit_ogg(file: &mut File, plan: &Plan) -> Result<Edited, WriteError> {
    rewind(file)?;
    let mut ogg = VorbisFile::read_from(file, vorbis_parse_options()).map_err(format_error)?;
    edit_vorbis_comments(ogg.vorbis_comments_mut(), plan)?;
    if let Some(edit) = &plan.cover {
        edit_pictures(ogg.vorbis_comments_mut(), edit)?;
    }
    rewind(file)?;
    ogg.save_to(file, WriteOptions::default())
        .map_err(format_error)?;
    Ok(Edited {
        format: WrittenFormat::OggVorbis,
        id3v2: None,
    })
}

// --------------------------------------------------------------------- MP4

const TITLE: [u8; 4] = *b"\xa9nam";
const ARTIST: [u8; 4] = *b"\xa9ART";
const ALBUM: [u8; 4] = *b"\xa9alb";
const ALBUM_ARTIST: [u8; 4] = *b"aART";
const COMPOSER: [u8; 4] = *b"\xa9wrt";
const COMMENT: [u8; 4] = *b"\xa9cmt";
const GENRE: [u8; 4] = *b"\xa9gen";
const GENRE_INDEX: [u8; 4] = *b"gnre";
const DATE: [u8; 4] = *b"\xa9day";
const COMPILATION: [u8; 4] = *b"cpil";

fn mp4_remove(ilst: &mut Ilst, ident: [u8; 4]) {
    ilst.remove(&AtomIdent::Fourcc(ident)).for_each(drop);
}

fn mp4_text(ilst: &mut Ilst, ident: [u8; 4], edit: &Edit<String>) {
    mp4_remove(ilst, ident);
    if let Edit::Set(value) = edit {
        ilst.insert(Atom::new(
            AtomIdent::Fourcc(ident),
            AtomData::UTF8(value.clone()),
        ));
    }
}

/// One atom with one data entry per value: how a multi-value is stored.
fn mp4_list(ilst: &mut Ilst, ident: [u8; 4], edit: &Edit<Vec<String>>) {
    mp4_remove(ilst, ident);
    if let Edit::Set(values) = edit {
        let data = values.iter().cloned().map(AtomData::UTF8).collect();
        if let Some(atom) = Atom::from_collection(AtomIdent::Fourcc(ident), data) {
            ilst.insert(atom);
        }
    }
}

fn mp4_position(
    ilst: &mut Ilst,
    track: bool,
    fields: PositionFields<'_>,
) -> Result<(), WriteError> {
    if fields.number.is_none() && fields.total.is_none() {
        return Ok(());
    }
    // A stored 0 means "not set".
    let nonzero = |value: Option<u32>| value.filter(|value| *value > 0);
    let current = if track {
        (nonzero(ilst.track()), nonzero(ilst.track_total()))
    } else {
        (nonzero(ilst.disk()), nonzero(ilst.disk_total()))
    };
    let (number, total) = merge_position(current, &fields)?;
    if track {
        ilst.remove_track();
        if let Some(number) = number {
            ilst.set_track(number);
        }
        if let Some(total) = total {
            ilst.set_track_total(total);
        }
    } else {
        ilst.remove_disk();
        if let Some(number) = number {
            ilst.set_disk(number);
        }
        if let Some(total) = total {
            ilst.set_disk_total(total);
        }
    }
    Ok(())
}

fn edit_mp4(file: &mut File, plan: &Plan) -> Result<Edited, WriteError> {
    rewind(file)?;
    let mut mp4 = Mp4File::read_from(file, ParseOptions::new()).map_err(format_error)?;
    if mp4.ilst().is_none() {
        mp4.set_ilst(Ilst::new());
    }
    let Some(ilst) = mp4.ilst_mut() else {
        return Err(WriteError::UnsupportedFormat);
    };
    if let Some(edit) = &plan.title {
        mp4_text(ilst, TITLE, edit);
    }
    if let Some(edit) = &plan.artists {
        mp4_list(ilst, ARTIST, edit);
    }
    if let Some(edit) = &plan.album {
        mp4_text(ilst, ALBUM, edit);
    }
    if let Some(edit) = &plan.album_artist {
        mp4_text(ilst, ALBUM_ARTIST, edit);
    }
    if plan.touches_track() {
        mp4_position(
            ilst,
            true,
            PositionFields::track(plan.track_number.as_ref(), plan.track_total.as_ref()),
        )?;
    }
    if plan.touches_disc() {
        mp4_position(
            ilst,
            false,
            PositionFields::disc(plan.disc_number.as_ref(), plan.disc_total.as_ref()),
        )?;
    }
    if let Some(edit) = &plan.date {
        mp4_remove(ilst, DATE);
        if let Edit::Set(timestamp) = edit {
            ilst.set_date(*timestamp);
        }
    }
    if let Some(edit) = &plan.genres {
        // `gnre` is the numbered form of the same field.
        mp4_remove(ilst, GENRE_INDEX);
        mp4_list(ilst, GENRE, edit);
    }
    if let Some(edit) = &plan.composer {
        mp4_text(ilst, COMPOSER, edit);
    }
    if let Some(edit) = &plan.compilation {
        mp4_remove(ilst, COMPILATION);
        if matches!(edit, Edit::Set(true)) {
            ilst.set_flag(AtomIdent::Fourcc(COMPILATION), true);
        }
    }
    if let Some(edit) = &plan.comment {
        mp4_text(ilst, COMMENT, edit);
    }
    if let Some(edit) = &plan.cover {
        ilst.remove_pictures();
        if let Edit::Set(cover) = edit {
            ilst.insert_picture(cover.picture.clone());
        }
    }
    rewind(file)?;
    mp4.save_to(file, WriteOptions::default())
        .map_err(format_error)?;
    Ok(Edited {
        format: WrittenFormat::M4a,
        id3v2: None,
    })
}

// --------------------------------------------------------------------- MP3

fn edit_mp3(file: &mut File, plan: &Plan) -> Result<Edited, WriteError> {
    let existing = id3v2::read_head(file)?;
    let old_len = existing.as_ref().map_or(0, |head| head.old_len);
    let (head, bytes) = id3v2::plan_head(existing, plan)?;
    id3v2::splice_head(file, old_len, &bytes)?;
    if id3v2::has_id3v1(file).map_err(WriteError::edit)? {
        update_id3v1(file, plan)?;
    }
    Ok(Edited {
        format: WrittenFormat::Mp3 {
            id3v2_version: head.version,
        },
        id3v2: Some(head),
    })
}

/// Updates the ID3v1 tag the file already has; the fields ID3v1 has no room
/// for (album artist, composer, disc, compilation, cover) are not written.
fn update_id3v1(file: &mut File, plan: &Plan) -> Result<(), WriteError> {
    rewind(file)?;
    let mpeg = MpegFile::read_from(file, ParseOptions::new()).map_err(format_error)?;
    let Some(mut tag) = mpeg.id3v1().cloned() else {
        return Ok(());
    };
    apply_id3v1(&mut tag, plan);
    rewind(file)?;
    tag.save_to(file, WriteOptions::default())
        .map_err(format_error)?;
    Ok(())
}

fn apply_id3v1(tag: &mut Id3v1Tag, plan: &Plan) {
    if let Some(edit) = &plan.title {
        match edit {
            Edit::Set(value) => tag.set_title(value.clone()),
            Edit::Clear => tag.remove_title(),
        }
    }
    if let Some(edit) = &plan.artists {
        match edit {
            Edit::Set(values) => tag.set_artist(values.join("; ")),
            Edit::Clear => tag.remove_artist(),
        }
    }
    if let Some(edit) = &plan.album {
        match edit {
            Edit::Set(value) => tag.set_album(value.clone()),
            Edit::Clear => tag.remove_album(),
        }
    }
    if let Some(edit) = &plan.comment {
        match edit {
            Edit::Set(value) => tag.set_comment(value.clone()),
            Edit::Clear => tag.remove_comment(),
        }
    }
    if let Some(edit) = &plan.genres {
        match edit {
            Edit::Set(values) => tag.set_genre(values.join("; ")),
            Edit::Clear => tag.remove_genre(),
        }
    }
    if let Some(edit) = &plan.date {
        match edit {
            Edit::Set(timestamp) => tag.set_date(*timestamp),
            Edit::Clear => tag.remove_date(),
        }
    }
    if let Some(edit) = &plan.track_number {
        match edit {
            // ID3v1.1 keeps the track in one byte.
            Edit::Set(number) if *number <= 255 => tag.set_track(*number),
            _ => tag.remove_track(),
        }
    }
}
