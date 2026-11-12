//! The engine's source-neutral stream description (V2-D24): the segments and
//! format fields of one resolved track. Cached `.fmp4.meta` sidecars hold a
//! serialized [`StreamPlan`], so its JSON form is persisted data and must stay
//! compatible.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::quality::Quality;
use crate::replay_gain::ReplayGain;

/// One media segment of a stream plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segment {
    pub url: String,
    pub start_ticks: u64,
    pub duration_ticks: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StreamPlan {
    pub init_url: Option<String>,
    pub segments: Vec<Segment>,
    /// Ticks per second for `Segment.start_ticks`/`duration_ticks`; 0 for a
    /// single-file source with no timing information.
    pub timescale: u64,
    pub codec: Option<String>,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u32>,
    /// Manifest bandwidth in kbps, when the manifest declares one.
    pub bitrate_kbps: Option<u32>,
    /// The quality the API says it served, or a value derived from the manifest.
    pub quality: Option<Quality>,
    /// FNV-1a 64 over the query-stripped URLs and format fields. `None` for
    /// plans built directly (tests, `StreamPlan::single`) — such plans bypass
    /// the cache.
    pub manifest_hash: Option<u64>,
    /// Loudness metadata from the source (all `None` when absent).
    pub replay_gain: ReplayGain,
}

impl StreamPlan {
    /// Media URLs in order.
    pub fn media_urls(&self) -> Vec<&str> {
        self.segments.iter().map(|s| s.url.as_str()).collect()
    }

    /// Low may hide implicit SBR/PS behind an AAC-LC codec string. Otherwise
    /// leave AAC-LC on the decoder unless HE-AAC is explicitly signaled.
    pub fn needs_he_aac(&self) -> bool {
        self.quality == Some(Quality::Low) || self.codec.as_deref().is_some_and(is_he_aac)
    }

    /// A single-file source with no segment timing (BTS manifests, tests).
    pub fn single(url: String) -> Self {
        Self {
            init_url: None,
            segments: vec![Segment {
                url,
                start_ticks: 0,
                duration_ticks: 0,
            }],
            timescale: 0,
            codec: None,
            sample_rate: None,
            bit_depth: None,
            bitrate_kbps: None,
            quality: None,
            manifest_hash: None,
            replay_gain: ReplayGain::default(),
        }
    }

    /// The plan with every URL removed: what a cached file needs to be decoded
    /// and described without the network. Signed CDN URLs must not be written
    /// to disk.
    pub fn without_urls(&self) -> StreamPlan {
        let mut plan = self.clone();
        plan.init_url = None;
        for segment in &mut plan.segments {
            segment.url.clear();
        }
        plan
    }

    /// The same plan starting at media segment `index`; the init segment is
    /// kept. Used to restart playback at a seek target.
    pub fn from_segment(&self, index: usize) -> StreamPlan {
        let mut plan = self.clone();
        plan.segments = self.segments.iter().skip(index).cloned().collect();
        plan
    }
}

/// How a source delivers a resolved track (V2 spec §4.2).
#[derive(Debug, Clone, PartialEq)]
pub enum StreamSource {
    /// Segmented or single-file playback through the stream plan and the disk
    /// cache (TIDAL today).
    Segmented(StreamPlan),
    /// A local file, read through the seekable read-ahead reader (V2-D35).
    File(PathBuf),
    /// One file over HTTP with per-request headers, for sources that reject
    /// tokens in URLs (Jellyfin, 2.x).
    Http {
        url: String,
        headers: Vec<(String, String)>,
    },
}

/// True for explicit HE-AAC codec strings (AAC + SBR/PS). Implicit SBR/PS
/// cannot be identified from an AAC-LC manifest codec string alone.
pub fn is_he_aac(codec: &str) -> bool {
    let codec = codec.to_ascii_lowercase();
    codec.contains("mp4a.40.5")
        || codec.contains("mp4a.40.05")
        || codec.contains("mp4a.40.29")
        || codec.contains("mp4a.40.029")
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::*;

    /// A plan in exactly the shape the current build writes.
    fn plan() -> StreamPlan {
        StreamPlan {
            init_url: Some("https://cdn.example/init.mp4".into()),
            segments: vec![
                Segment {
                    url: "https://cdn.example/0.m4s".into(),
                    start_ticks: 0,
                    duration_ticks: 96_000,
                },
                Segment {
                    url: "https://cdn.example/1.m4s".into(),
                    start_ticks: 96_000,
                    duration_ticks: 96_000,
                },
            ],
            timescale: 96_000,
            codec: Some("flac".into()),
            sample_rate: Some(44_100),
            bit_depth: Some(16),
            bitrate_kbps: Some(900),
            quality: Some(Quality::Lossless),
            manifest_hash: Some(123_456_789),
            replay_gain: ReplayGain {
                track_gain_db: Some(-6.5),
                track_peak: Some(0.5),
                album_gain_db: Some(-6.0),
                album_peak: Some(1.0),
            },
        }
    }

    #[test]
    fn reads_the_cached_sidecar_shape() {
        let json = r#"{
            "init_url": "https://cdn.example/init.mp4",
            "segments": [
                { "url": "https://cdn.example/0.m4s", "start_ticks": 0, "duration_ticks": 96000 },
                { "url": "https://cdn.example/1.m4s", "start_ticks": 96000, "duration_ticks": 96000 }
            ],
            "timescale": 96000,
            "codec": "flac",
            "sample_rate": 44100,
            "bit_depth": 16,
            "bitrate_kbps": 900,
            "quality": "lossless",
            "manifest_hash": 123456789,
            "replay_gain": {
                "track_gain_db": -6.5,
                "track_peak": 0.5,
                "album_gain_db": -6.0,
                "album_peak": 1.0
            }
        }"#;
        let read: StreamPlan = serde_json::from_str(json).unwrap();
        assert_eq!(read, plan());
        assert_eq!(
            serde_json::to_value(&read).unwrap(),
            serde_json::from_str::<Value>(json).unwrap()
        );
    }

    #[test]
    fn writes_the_byte_compatible_sidecar() {
        assert_eq!(
            serde_json::to_string(&plan()).unwrap(),
            concat!(
                r#"{"init_url":"https://cdn.example/init.mp4","#,
                r#""segments":["#,
                r#"{"url":"https://cdn.example/0.m4s","start_ticks":0,"duration_ticks":96000},"#,
                r#"{"url":"https://cdn.example/1.m4s","start_ticks":96000,"duration_ticks":96000}"#,
                r#"],"timescale":96000,"codec":"flac","sample_rate":44100,"bit_depth":16,"#,
                r#""bitrate_kbps":900,"quality":"lossless","manifest_hash":123456789,"#,
                r#""replay_gain":{"track_gain_db":-6.5,"track_peak":0.5,"album_gain_db":-6.0,"album_peak":1.0}}"#,
            )
        );
    }

    #[test]
    fn reads_a_plan_whose_urls_were_removed() {
        let plan = plan().without_urls();
        assert_eq!(plan.init_url, None);
        assert!(plan.segments.iter().all(|segment| segment.url.is_empty()));
        assert_eq!(plan.timescale, 96_000);
        assert_eq!(plan.codec.as_deref(), Some("flac"));
        assert_eq!(plan.quality, Some(Quality::Lossless));

        let text = serde_json::to_string(&plan).unwrap();
        assert!(text.contains(r#""url":"""#));
        assert_eq!(serde_json::from_str::<StreamPlan>(&text).unwrap(), plan);
    }

    #[test]
    fn media_urls_follow_segment_order() {
        assert_eq!(
            plan().media_urls(),
            ["https://cdn.example/0.m4s", "https://cdn.example/1.m4s"]
        );
        assert!(
            StreamPlan::single("https://cdn.example/a.mp4".into())
                .media_urls()
                .len()
                == 1
        );
    }

    #[test]
    fn from_segment_keeps_the_init_and_skips_earlier_media() {
        let plan = plan();
        let tail = plan.from_segment(1);
        assert_eq!(tail.init_url, plan.init_url);
        assert_eq!(tail.media_urls(), ["https://cdn.example/1.m4s"]);
        assert_eq!(tail.segments[0].start_ticks, 96_000);
        assert_eq!(tail.timescale, plan.timescale);
        assert_eq!(plan.from_segment(2).segments.len(), 0);
        assert_eq!(plan.segments.len(), 2, "the original plan is unchanged");
    }

    #[test]
    fn single_has_no_timing_or_format() {
        let plan = StreamPlan::single("https://cdn.example/a.mp4".into());
        assert_eq!(plan.init_url, None);
        assert_eq!(plan.timescale, 0);
        assert_eq!(plan.media_urls(), ["https://cdn.example/a.mp4"]);
        assert_eq!(plan.quality, None);
        assert_eq!(plan.manifest_hash, None);
        assert_eq!(plan.replay_gain, ReplayGain::default());
    }

    #[test]
    fn needs_he_aac_for_low_quality_or_an_he_aac_codec() {
        let mut plan = StreamPlan::single("https://cdn.example/a.mp4".into());
        assert!(!plan.needs_he_aac());
        plan.codec = Some("mp4a.40.2".into());
        assert!(!plan.needs_he_aac());
        plan.codec = Some("mp4a.40.5".into());
        assert!(plan.needs_he_aac());

        let low = StreamPlan {
            quality: Some(Quality::Low),
            codec: Some("mp4a.40.2".into()),
            ..StreamPlan::single("https://cdn.example/a.mp4".into())
        };
        assert!(low.needs_he_aac());
    }

    #[test]
    fn is_he_aac_matches_explicit_aac_sbr_strings() {
        for yes in [
            "mp4a.40.5",
            "mp4a.40.05",
            "mp4a.40.29",
            "mp4a.40.029",
            "MP4A.40.5",
            "audio/mp4a.40.5",
        ] {
            assert!(is_he_aac(yes), "{yes}");
        }
        for no in ["mp4a.40.2", "aac", "flac", "alac", ""] {
            assert!(!is_he_aac(no), "{no}");
        }
    }

    #[test]
    fn stream_source_carries_the_three_delivery_kinds() {
        let segmented = StreamSource::Segmented(StreamPlan::single("https://x/a.mp4".into()));
        let file = StreamSource::File(PathBuf::from(r"C:\music\a.flac"));
        let http = StreamSource::Http {
            url: "https://jf.example/Audio/1/stream".into(),
            headers: vec![("Authorization".into(), "Bearer x".into())],
        };
        assert_ne!(segmented, file);
        assert_ne!(file, http);
        assert_eq!(http.clone(), http);
        assert!(matches!(segmented, StreamSource::Segmented(_)));
        assert!(matches!(http, StreamSource::Http { .. }));
    }

    #[test]
    fn stream_types_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Segment>();
        assert_send_sync::<StreamPlan>();
        assert_send_sync::<StreamSource>();
    }

    #[test]
    fn segment_json_shape_is_stable() {
        assert_eq!(
            serde_json::to_value(Segment {
                url: "https://cdn.example/0.m4s".into(),
                start_ticks: 0,
                duration_ticks: 96_000,
            })
            .unwrap(),
            json!({ "url": "https://cdn.example/0.m4s", "start_ticks": 0, "duration_ticks": 96000 })
        );
    }
}
