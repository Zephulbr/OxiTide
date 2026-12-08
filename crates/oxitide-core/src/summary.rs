//! The shared catalog shapes every source can produce (V2-D25).
//!
//! These are what the generic pages, the queue and the phone remote render:
//! each source keeps its rich types for its own pages. Optional fields are
//! omitted when absent and read as absent when the key is missing, so a source
//! reports only what it knows.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::error::SourceError;
use crate::quality::{AudioFormat, Quality};
use crate::refs::{AlbumRef, ArtRef, ArtistLink, ArtistRef, TrackRef};

/// A track as the shared surfaces show it.
///
/// `available` is false for a local track with no reachable location (V2-D7):
/// the row still renders, but cannot be played.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackSummary {
    pub track: TrackRef,
    pub title: String,
    /// The display string: the names already joined for one line.
    pub artist: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artists: Vec<ArtistLink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_ref: Option<AlbumRef>,
    pub duration_secs: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art: Option<ArtRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_number: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc_number: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explicit: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<AudioFormat>,
    /// The best tier a streaming source offers this track (TIDAL's catalogue tier,
    /// UP-D3): what its quality badge names. `None` for a file, whose `format` says
    /// what it is, and when the source did not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<Quality>,
    /// Defaults to true: neither TIDAL payloads nor 1.x records carried it.
    #[serde(default = "available_by_default")]
    pub available: bool,
}

impl TrackSummary {
    /// The smallest usable summary: no artists, album, art, numbers, year,
    /// explicit flag or format, and available. Fields are public, so the rest
    /// is filled with a struct update.
    pub fn new(
        track: TrackRef,
        title: impl Into<String>,
        artist: impl Into<String>,
        duration_secs: u32,
    ) -> Self {
        Self {
            track,
            title: title.into(),
            artist: artist.into(),
            artists: Vec::new(),
            album: None,
            album_ref: None,
            duration_secs,
            art: None,
            track_number: None,
            disc_number: None,
            year: None,
            explicit: None,
            format: None,
            quality: None,
            available: true,
        }
    }
}

fn available_by_default() -> bool {
    true
}

/// An album in a grid or list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumSummary {
    pub album: AlbumRef,
    pub title: String,
    /// The display string: the names already joined for one line.
    pub artist: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artists: Vec<ArtistLink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art: Option<ArtRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_count: Option<u32>,
    pub compilation: bool,
}

impl AlbumSummary {
    /// The smallest usable summary: no artists, year, art or track count, not
    /// a compilation.
    pub fn new(album: AlbumRef, title: impl Into<String>, artist: impl Into<String>) -> Self {
        Self {
            album,
            title: title.into(),
            artist: artist.into(),
            artists: Vec::new(),
            year: None,
            art: None,
            track_count: None,
            compilation: false,
        }
    }
}

/// An artist in a list or a name link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistSummary {
    pub artist: ArtistRef,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art: Option<ArtRef>,
    /// Four album covers that stand in for a picture the source does not have
    /// (the artists grid draws them as a collage, UP plan T6). Empty when the
    /// source has a picture, or fewer than four covers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub covers: Vec<ArtRef>,
}

impl ArtistSummary {
    /// The smallest usable summary: no art.
    pub fn new(artist: ArtistRef, name: impl Into<String>) -> Self {
        Self {
            artist,
            name: name.into(),
            art: None,
            covers: Vec::new(),
        }
    }
}

/// Batch summaries by ref: the shared catalog read every surface uses
/// (V2-D25).
#[async_trait]
pub trait Metadata: Send + Sync {
    /// One entry per input ref, in the same order; `None` for a ref this
    /// source does not know. An error fails the whole batch.
    async fn track_summaries(
        &self,
        tracks: &[TrackRef],
    ) -> Result<Vec<Option<TrackSummary>>, SourceError>;
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const ART: &str = "tidal:0f8fad5b-d9cb-469f-a165-70867728950e";

    fn full_track() -> TrackSummary {
        TrackSummary {
            track: TrackRef::tidal(77646170),
            title: "Voodoo People".into(),
            artist: "The Prodigy".into(),
            artists: vec![ArtistLink {
                artist: ArtistRef::tidal(56),
                name: "The Prodigy".into(),
            }],
            album: Some("Music for the Jilted Generation".into()),
            album_ref: Some(AlbumRef::tidal(34)),
            duration_secs: 337,
            art: Some(ArtRef::parse(ART).unwrap()),
            track_number: Some(3),
            disc_number: Some(1),
            year: Some(1994),
            explicit: Some(true),
            format: Some(AudioFormat {
                codec: Some("flac".into()),
                sample_rate: Some(44_100),
                bit_depth: Some(16),
                channels: Some(2),
                bitrate_kbps: Some(900),
            }),
            quality: Some(Quality::Lossless),
            available: true,
        }
    }

    fn sparse_track() -> TrackSummary {
        TrackSummary {
            track: TrackRef::parse("local:f3k9a").unwrap(),
            title: "Untitled".into(),
            artist: "Unknown artist".into(),
            artists: Vec::new(),
            album: None,
            album_ref: None,
            duration_secs: 0,
            art: None,
            track_number: None,
            disc_number: None,
            year: None,
            explicit: None,
            format: None,
            quality: None,
            available: true,
        }
    }

    #[test]
    fn track_summary_pins_the_full_shape() {
        assert_eq!(
            serde_json::to_value(full_track()).unwrap(),
            json!({
                "track": "tidal:77646170",
                "title": "Voodoo People",
                "artist": "The Prodigy",
                "artists": [{ "ref": "tidal:56", "name": "The Prodigy" }],
                "album": "Music for the Jilted Generation",
                "album_ref": "tidal:34",
                "duration_secs": 337,
                "art": ART,
                "track_number": 3,
                "disc_number": 1,
                "year": 1994,
                "explicit": true,
                "format": {
                    "codec": "flac",
                    "sample_rate": 44100,
                    "bit_depth": 16,
                    "channels": 2,
                    "bitrate_kbps": 900,
                },
                "quality": "lossless",
                "available": true,
            })
        );
        assert_eq!(
            serde_json::from_value::<TrackSummary>(serde_json::to_value(full_track()).unwrap())
                .unwrap(),
            full_track()
        );
    }

    #[test]
    fn track_summary_omits_absent_optionals() {
        assert_eq!(
            serde_json::to_value(sparse_track()).unwrap(),
            json!({
                "track": "local:f3k9a",
                "title": "Untitled",
                "artist": "Unknown artist",
                "duration_secs": 0,
                "available": true,
            })
        );
    }

    #[test]
    fn track_summary_available_defaults_to_true() {
        let read: TrackSummary = serde_json::from_value(json!({
            "track": "local:f3k9a",
            "title": "Untitled",
            "artist": "Unknown artist",
            "duration_secs": 0,
        }))
        .unwrap();
        assert!(read.available);
        assert_eq!(read, sparse_track());

        let unavailable = TrackSummary {
            available: false,
            ..sparse_track()
        };
        let value = serde_json::to_value(&unavailable).unwrap();
        assert_eq!(value.get("available"), Some(&json!(false)));
        assert_eq!(
            serde_json::from_value::<TrackSummary>(value).unwrap(),
            unavailable
        );
    }

    fn full_album() -> AlbumSummary {
        AlbumSummary {
            album: AlbumRef::tidal(34),
            title: "Music for the Jilted Generation".into(),
            artist: "The Prodigy".into(),
            artists: vec![ArtistLink {
                artist: ArtistRef::tidal(56),
                name: "The Prodigy".into(),
            }],
            year: Some(1994),
            art: Some(ArtRef::parse(ART).unwrap()),
            track_count: Some(13),
            compilation: false,
        }
    }

    #[test]
    fn album_summary_pins_its_shape() {
        assert_eq!(
            serde_json::to_value(full_album()).unwrap(),
            json!({
                "album": "tidal:34",
                "title": "Music for the Jilted Generation",
                "artist": "The Prodigy",
                "artists": [{ "ref": "tidal:56", "name": "The Prodigy" }],
                "year": 1994,
                "art": ART,
                "track_count": 13,
                "compilation": false,
            })
        );
        assert_eq!(
            serde_json::to_value(AlbumSummary {
                album: AlbumRef::parse("local:album-1").unwrap(),
                title: "Live at the Pub".into(),
                artist: "A".into(),
                artists: Vec::new(),
                year: None,
                art: None,
                track_count: None,
                compilation: true,
            })
            .unwrap(),
            json!({
                "album": "local:album-1",
                "title": "Live at the Pub",
                "artist": "A",
                "compilation": true,
            })
        );
    }

    #[test]
    fn album_summary_reads_what_it_writes() {
        let album = full_album();
        let text = serde_json::to_string(&album).unwrap();
        assert_eq!(serde_json::from_str::<AlbumSummary>(&text).unwrap(), album);
    }

    #[test]
    fn artist_summary_pins_its_shape() {
        assert_eq!(
            serde_json::to_value(ArtistSummary {
                artist: ArtistRef::tidal(56),
                name: "The Prodigy".into(),
                art: Some(ArtRef::parse(ART).unwrap()),
                covers: Vec::new(),
            })
            .unwrap(),
            json!({ "artist": "tidal:56", "name": "The Prodigy", "art": ART })
        );
        assert_eq!(
            serde_json::to_value(ArtistSummary {
                artist: ArtistRef::parse("local:artist-1").unwrap(),
                name: "A".into(),
                art: None,
                covers: Vec::new(),
            })
            .unwrap(),
            json!({ "artist": "local:artist-1", "name": "A" })
        );
        let cover = ArtRef::parse(ART).unwrap();
        assert_eq!(
            serde_json::to_value(ArtistSummary {
                covers: vec![cover.clone(); 4],
                ..ArtistSummary::new(ArtistRef::parse("local:artist-1").unwrap(), "A")
            })
            .unwrap(),
            json!({ "artist": "local:artist-1", "name": "A", "covers": [ART, ART, ART, ART] })
        );
    }

    #[test]
    fn summaries_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<TrackSummary>();
        assert_send_sync::<AlbumSummary>();
        assert_send_sync::<ArtistSummary>();
    }

    #[test]
    fn constructors_start_from_the_empty_shape() {
        assert_eq!(
            serde_json::to_value(TrackSummary::new(
                TrackRef::tidal(1),
                "Title",
                "Artist",
                200
            ))
            .unwrap(),
            json!({
                "track": "tidal:1",
                "title": "Title",
                "artist": "Artist",
                "duration_secs": 200,
                "available": true,
            })
        );
        assert_eq!(
            serde_json::to_value(AlbumSummary::new(AlbumRef::tidal(2), "Album", "Artist")).unwrap(),
            json!({
                "album": "tidal:2",
                "title": "Album",
                "artist": "Artist",
                "compilation": false,
            })
        );
        assert_eq!(
            serde_json::to_value(ArtistSummary::new(ArtistRef::tidal(3), "Artist")).unwrap(),
            json!({ "artist": "tidal:3", "name": "Artist" })
        );
    }

    #[test]
    fn struct_update_fills_optional_fields_on_a_constructed_summary() {
        let track = TrackSummary {
            year: Some(1994),
            track_number: Some(3),
            ..TrackSummary::new(TrackRef::tidal(1), "Title", "Artist", 200)
        };
        assert_eq!(
            serde_json::to_value(&track).unwrap(),
            json!({
                "track": "tidal:1",
                "title": "Title",
                "artist": "Artist",
                "duration_secs": 200,
                "track_number": 3,
                "year": 1994,
                "available": true,
            })
        );

        let album = AlbumSummary {
            year: Some(1994),
            ..AlbumSummary::new(AlbumRef::tidal(2), "Album", "Artist")
        };
        assert_eq!(album.year, Some(1994));

        let artist = ArtistSummary {
            art: Some(ArtRef::parse(ART).unwrap()),
            ..ArtistSummary::new(ArtistRef::tidal(3), "Artist")
        };
        assert!(artist.art.is_some());
    }
}
