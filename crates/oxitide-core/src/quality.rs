//! Neutral quality and format descriptors (V2-D18 / V2-D24). Mapping a
//! quality onto a source's own parameter stays with that source.

use serde::{Deserialize, Serialize};

/// The playback quality a source is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    Low,
    High,
    Lossless,
    Max,
}

impl Quality {
    /// Lowercase name used in cache file names and user-facing errors.
    pub fn label(self) -> &'static str {
        match self {
            Quality::Low => "low",
            Quality::High => "high",
            Quality::Lossless => "lossless",
            Quality::Max => "max",
        }
    }
}

/// The neutral descriptor behind the format line (V2-D18): what a source
/// actually serves. Every field is optional because sources report different
/// amounts, and `bitrate_kbps` matters only for lossy formats.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AudioFormat {
    pub codec: Option<String>,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u32>,
    pub channels: Option<u8>,
    pub bitrate_kbps: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_serializes_lowercase() {
        for (quality, text) in [
            (Quality::Low, "\"low\""),
            (Quality::High, "\"high\""),
            (Quality::Lossless, "\"lossless\""),
            (Quality::Max, "\"max\""),
        ] {
            assert_eq!(serde_json::to_string(&quality).unwrap(), text);
            assert_eq!(serde_json::from_str::<Quality>(text).unwrap(), quality);
        }
    }

    #[test]
    fn labels_match_the_serde_names() {
        assert_eq!(Quality::Low.label(), "low");
        assert_eq!(Quality::High.label(), "high");
        assert_eq!(Quality::Lossless.label(), "lossless");
        assert_eq!(Quality::Max.label(), "max");
    }

    #[test]
    fn quality_rejects_unknown_names() {
        for text in ["\"hi-res\"", "\"Max\"", "\"HI_RES_LOSSLESS\"", "0"] {
            assert!(serde_json::from_str::<Quality>(text).is_err(), "{text}");
        }
    }

    #[test]
    fn audio_format_round_trips() {
        let format = AudioFormat {
            codec: Some("flac".into()),
            sample_rate: Some(44_100),
            bit_depth: Some(16),
            channels: Some(2),
            bitrate_kbps: None,
        };
        let text = serde_json::to_string(&format).unwrap();
        assert_eq!(
            text,
            r#"{"codec":"flac","sample_rate":44100,"bit_depth":16,"channels":2,"bitrate_kbps":null}"#
        );
        assert_eq!(serde_json::from_str::<AudioFormat>(&text).unwrap(), format);
    }

    #[test]
    fn audio_format_default_is_empty() {
        assert_eq!(
            AudioFormat::default(),
            AudioFormat {
                codec: None,
                sample_rate: None,
                bit_depth: None,
                channels: None,
                bitrate_kbps: None,
            }
        );
    }
}
