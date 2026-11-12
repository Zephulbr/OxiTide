//! The one error a source returns (V2-D25).

use thiserror::Error;

/// Why a source could not play or fetch something. The variant carries the
/// source's own message; the engine and the phone remote branch on the variant,
/// never on the text.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SourceError {
    /// The source cannot play this item: forbidden, region-locked, or the
    /// local file's volume is absent.
    #[error("{0}")]
    Unavailable(String),
    /// No such item.
    #[error("{0}")]
    NotFound(String),
    /// The session is gone; the user must sign in.
    #[error("{0}")]
    Auth(String),
    /// A failure a retry may cure: transport, rate limit, 5xx.
    #[error("{0}")]
    Network(String),
    /// The source knows it is offline.
    #[error("{0}")]
    Offline(String),
    /// The source has no such capability.
    #[error("{0}")]
    Unsupported(String),
    /// Anything else.
    #[error("{0}")]
    Other(String),
}

impl SourceError {
    /// Whether the same request could succeed on a retry.
    pub fn is_transient(&self) -> bool {
        matches!(self, SourceError::Network(_))
    }

    /// Whether the item itself cannot be played, so playback should skip to
    /// the next queue item. A capability gap (`Unsupported`) is not a missing
    /// item: it must not skip silently.
    pub fn is_track_unavailable(&self) -> bool {
        matches!(self, SourceError::Unavailable(_) | SourceError::NotFound(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_variant() -> Vec<(SourceError, &'static str)> {
        vec![
            (SourceError::Unavailable("forbidden".into()), "forbidden"),
            (SourceError::NotFound("gone".into()), "gone"),
            (SourceError::Auth("sign in".into()), "sign in"),
            (SourceError::Network("reset".into()), "reset"),
            (SourceError::Offline("offline".into()), "offline"),
            (SourceError::Unsupported("no lyrics".into()), "no lyrics"),
            (SourceError::Other("boom".into()), "boom"),
        ]
    }

    #[test]
    fn each_variant_shows_its_message() {
        for (error, message) in every_variant() {
            assert_eq!(error.to_string(), message);
        }
    }

    #[test]
    fn only_network_errors_are_transient() {
        for (error, _) in every_variant() {
            assert_eq!(
                error.is_transient(),
                matches!(error, SourceError::Network(_)),
                "{error:?}"
            );
        }
    }

    #[test]
    fn unavailable_and_not_found_are_track_unavailable() {
        for (error, _) in every_variant() {
            assert_eq!(
                error.is_track_unavailable(),
                matches!(
                    error,
                    SourceError::Unavailable(_) | SourceError::NotFound(_)
                ),
                "{error:?}"
            );
        }
    }

    #[test]
    fn is_a_standard_error() {
        let error: &dyn std::error::Error = &SourceError::Other("boom".into());
        assert_eq!(error.to_string(), "boom");
    }
}
