//! Loudness metadata shared by every source (V2-D24).

use serde::{Deserialize, Serialize};

/// Gains in dB, peaks as linear sample amplitude (1.0 = full scale). Each
/// field is absent when the source omits it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ReplayGain {
    pub track_gain_db: Option<f32>,
    pub track_peak: Option<f32>,
    pub album_gain_db: Option<f32>,
    pub album_peak: Option<f32>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn default_is_no_gain() {
        assert_eq!(
            ReplayGain::default(),
            ReplayGain {
                track_gain_db: None,
                track_peak: None,
                album_gain_db: None,
                album_peak: None,
            }
        );
    }

    #[test]
    fn round_trips_the_playbackinfo_shape() {
        let gain = ReplayGain {
            track_gain_db: Some(-6.5),
            track_peak: Some(0.5),
            album_gain_db: Some(-6.0),
            album_peak: Some(1.0),
        };
        let text = serde_json::to_string(&gain).unwrap();
        assert_eq!(
            text,
            r#"{"track_gain_db":-6.5,"track_peak":0.5,"album_gain_db":-6.0,"album_peak":1.0}"#
        );
        assert_eq!(serde_json::from_str::<ReplayGain>(&text).unwrap(), gain);
    }

    #[test]
    fn missing_values_are_null() {
        let gain = ReplayGain {
            track_gain_db: Some(-6.5),
            ..ReplayGain::default()
        };
        assert_eq!(
            serde_json::to_value(gain).unwrap(),
            json!({
                "track_gain_db": -6.5,
                "track_peak": null,
                "album_gain_db": null,
                "album_peak": null,
            })
        );
    }
}
