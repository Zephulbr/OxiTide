//! V2-D33 step 4: what the rewritten copy must prove before it replaces the
//! original.
//!
//! The copy is read back the way the app reads any file ([`crate::tags`]), and
//! what it holds must be exactly what the original held with the request
//! applied: every field the request touched has its new value, and every other
//! field, including ones the editor never writes (ReplayGain, lyrics,
//! MusicBrainz ids), has the value it had. Then the audio must be the same
//! audio, and the first frames must decode.

use std::fs::File;
use std::path::Path;

use lofty::file::FileType;
use lofty::tag::items::Timestamp;
use oxitide_core::ReplayGain;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::codecs::CodecParameters;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use super::change::{merge_position, Edit, Plan, PositionFields, TagField};
use super::{VerifyCheck, WriteError};
use crate::tags::{self, Cover, FileTags};

/// Every editable field plus the fields the editor must leave alone, as read
/// from a file.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Fields {
    title: Option<String>,
    artists: Vec<String>,
    album: Option<String>,
    album_artist: Option<String>,
    track_number: Option<u32>,
    track_total: Option<u32>,
    disc_number: Option<u32>,
    disc_total: Option<u32>,
    date: Option<Timestamp>,
    genres: Vec<String>,
    composer: Option<String>,
    compilation: bool,
    comment: Option<String>,
    cover: Option<Vec<u8>>,
    // Never written by the editor: they must come back unchanged.
    replay_gain: ReplayGain,
    explicit: Option<bool>,
    has_lyrics: bool,
    musicbrainz_artist_ids: Vec<String>,
    musicbrainz_album_artist_id: Option<String>,
}

/// A file read for verification: the fields, plus what the report needs.
pub(super) struct Read {
    pub fields: Fields,
    pub tags: FileTags,
    pub cover: Option<Cover>,
}

/// Reads `path` as `file_type` (its name may say nothing: the copy is
/// `.<name>.oxitide-tmp`).
pub(super) fn read(path: &Path, file_type: FileType) -> Result<Read, WriteError> {
    let (tags, cover, extras) = tags::read_as(path, file_type)
        .map_err(|error| WriteError::Unreadable(error.to_string()))?;
    // A stored 0 stands for "not set".
    let nonzero = |value: Option<u32>| value.filter(|value| *value > 0);
    let fields = Fields {
        title: tags.title.clone(),
        artists: tags.artists.clone(),
        album: tags.album.clone(),
        album_artist: tags.album_artist.clone(),
        track_number: nonzero(tags.track_number),
        track_total: nonzero(tags.track_total),
        disc_number: nonzero(tags.disc_number),
        disc_total: nonzero(tags.disc_total),
        date: extras.date,
        genres: tags.genres.clone(),
        composer: extras.composer,
        compilation: tags.compilation,
        comment: extras.comment,
        cover: cover.as_ref().map(|cover| cover.data.clone()),
        replay_gain: tags.replay_gain,
        explicit: tags.explicit,
        has_lyrics: tags.has_lyrics,
        musicbrainz_artist_ids: tags.musicbrainz_artist_ids.clone(),
        musicbrainz_album_artist_id: tags.musicbrainz_album_artist_id.clone(),
    };
    Ok(Read {
        fields,
        tags,
        cover,
    })
}

impl Fields {
    /// What this file must read back as after `plan` is written.
    pub(super) fn expected(&self, plan: &Plan) -> Result<Fields, WriteError> {
        let mut next = self.clone();
        if let Some(edit) = &plan.title {
            next.title = set_or_clear(edit, |value| Some(value.clone()));
        }
        if let Some(edit) = &plan.artists {
            next.artists = match edit {
                Edit::Set(values) => tags::split_names(values.clone()),
                Edit::Clear => Vec::new(),
            };
        }
        if let Some(edit) = &plan.album {
            next.album = set_or_clear(edit, |value| Some(value.clone()));
        }
        if let Some(edit) = &plan.album_artist {
            next.album_artist = set_or_clear(edit, |value| Some(value.clone()));
        }
        if plan.touches_track() {
            let fields =
                PositionFields::track(plan.track_number.as_ref(), plan.track_total.as_ref());
            (next.track_number, next.track_total) =
                merge_position((self.track_number, self.track_total), &fields)?;
        }
        if plan.touches_disc() {
            let fields = PositionFields::disc(plan.disc_number.as_ref(), plan.disc_total.as_ref());
            (next.disc_number, next.disc_total) =
                merge_position((self.disc_number, self.disc_total), &fields)?;
        }
        if let Some(edit) = &plan.date {
            next.date = set_or_clear(edit, |value| Some(*value));
        }
        if let Some(edit) = &plan.genres {
            next.genres = match edit {
                Edit::Set(values) => tags::split_names(values.clone()),
                Edit::Clear => Vec::new(),
            };
        }
        if let Some(edit) = &plan.composer {
            next.composer = set_or_clear(edit, |value| Some(value.clone()));
        }
        if let Some(edit) = &plan.compilation {
            next.compilation = matches!(edit, Edit::Set(true));
        }
        if let Some(edit) = &plan.comment {
            next.comment = set_or_clear(edit, |value| Some(value.clone()));
        }
        if let Some(edit) = &plan.cover {
            next.cover = set_or_clear(edit, |cover| Some(cover.data.clone()));
        }
        Ok(next)
    }

    /// The first field in which `self` (read from the copy) differs from
    /// `expected`.
    pub(super) fn first_difference(&self, expected: &Fields) -> Option<VerifyCheck> {
        let editable = [
            (TagField::Title, self.title == expected.title),
            (TagField::Artists, self.artists == expected.artists),
            (TagField::Album, self.album == expected.album),
            (
                TagField::AlbumArtist,
                self.album_artist == expected.album_artist,
            ),
            (
                TagField::TrackNumber,
                self.track_number == expected.track_number,
            ),
            (
                TagField::TrackTotal,
                self.track_total == expected.track_total,
            ),
            (
                TagField::DiscNumber,
                self.disc_number == expected.disc_number,
            ),
            (TagField::DiscTotal, self.disc_total == expected.disc_total),
            (TagField::Year, self.date == expected.date),
            (TagField::Genres, self.genres == expected.genres),
            (TagField::Composer, self.composer == expected.composer),
            (
                TagField::Compilation,
                self.compilation == expected.compilation,
            ),
            (TagField::Comment, self.comment == expected.comment),
            (TagField::FrontCover, self.cover == expected.cover),
        ];
        if let Some((field, _)) = editable.into_iter().find(|(_, same)| !same) {
            return Some(VerifyCheck::Field(field));
        }
        let untouched = [
            ("replay_gain", self.replay_gain == expected.replay_gain),
            ("explicit", self.explicit == expected.explicit),
            ("lyrics", self.has_lyrics == expected.has_lyrics),
            (
                "musicbrainz",
                self.musicbrainz_artist_ids == expected.musicbrainz_artist_ids
                    && self.musicbrainz_album_artist_id == expected.musicbrainz_album_artist_id,
            ),
        ];
        untouched
            .into_iter()
            .find(|(_, same)| !same)
            .map(|(name, _)| VerifyCheck::Untouched(name))
    }
}

fn set_or_clear<T, U>(edit: &Edit<T>, set: impl FnOnce(&T) -> Option<U>) -> Option<U> {
    match edit {
        Edit::Set(value) => set(value),
        Edit::Clear => None,
    }
}

/// Probes the file and decodes its first packets with `symphonia`, the
/// decoder the engine plays it with.
///
/// A decoder may reject a packet or two at the start of a stream (an MP3's bit
/// reservoir, an AAC priming frame), so one decoded packet among the first
/// sixteen is enough; none, or an unreadable stream, fails.
pub(super) fn decodes(path: &Path, extension: Option<&str>) -> Result<(), String> {
    const PACKETS: usize = 16;
    let file = File::open(path).map_err(|error| error.to_string())?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = extension {
        hint.with_extension(extension);
    }
    let mut reader = symphonia::default::get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|error| error.to_string())?;
    let (track_id, params) = {
        let track = reader
            .default_track(TrackType::Audio)
            .ok_or("no audio track")?;
        match track.codec_params.as_ref() {
            Some(CodecParameters::Audio(params)) => (track.id, params.clone()),
            _ => return Err("no audio parameters".to_owned()),
        }
    };
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(|error| error.to_string())?;
    let mut seen = 0;
    let mut decoded = 0;
    while seen < PACKETS {
        let packet = match reader.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(error) => return Err(error.to_string()),
        };
        if packet.track_id != track_id {
            continue;
        }
        seen += 1;
        match decoder.decode(&packet) {
            Ok(_) => decoded += 1,
            Err(SymphoniaError::DecodeError(_)) => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    if decoded == 0 {
        return Err(if seen == 0 {
            "no audio packets".to_owned()
        } else {
            "no packet decoded".to_owned()
        });
    }
    Ok(())
}
