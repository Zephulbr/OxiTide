use oxitide_core::SourceError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    /// The source's own failure. Its message is the full rendering shown to
    /// the user (`tidal error: …` for TIDAL), or a manifest error's own text.
    #[error(transparent)]
    Source(#[from] SourceError),
    #[error("fetch error: {0}")]
    Fetch(String),
    /// The CDN refused a media URL (a 4xx other than 429, typically an
    /// expired signed URL). Retrying the same URL is pointless; a fresh
    /// resolve is not.
    #[error("fetch error: {0}")]
    FetchRejected(String),
    /// A download rode out a lost network for its whole retry budget
    /// (`retry::NETWORK_LIMIT`); the engine must not wait all over again.
    #[error("network unavailable: {0}")]
    NetworkLost(String),
    #[error("decode error: {0}")]
    Decode(String),
    #[error("{0}")]
    Output(String),
    #[error("track unavailable at {0}; enable fallback or lower the streaming quality")]
    Unavailable(String),
    #[error("unsupported audio: {0}")]
    Unsupported(String),
    /// A local file could not be opened, read, probed or decoded. Never
    /// retried: the file is either there and readable or it is not.
    #[error("local file {0}")]
    File(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    /// A cast command the engine refused (`Engine::start_render` /
    /// `stop_render`).
    #[error(transparent)]
    Cast(#[from] crate::render::CastError),
}

impl Error {
    /// Whether this failure means the track itself cannot be played and
    /// playback should skip to the next queue item. Transient fetch/decode
    /// failures, auth expiry, and quality-policy errors are not skippable.
    pub fn is_track_unavailable(&self) -> bool {
        match self {
            Error::Source(error) => error.is_track_unavailable(),
            Error::Unsupported(_) | Error::File(_) => true,
            _ => false,
        }
    }

    /// Whether starting the track again could succeed: a network or TIDAL
    /// hiccup while resolving, or a failed segment fetch (a fresh resolve
    /// also replaces signed CDN URLs that may have expired while the track
    /// waited as the prefetch).
    pub fn is_transient(&self) -> bool {
        match self {
            Error::Source(error) => error.is_transient(),
            Error::Fetch(_) | Error::FetchRejected(_) => true,
            _ => false,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_error_keeps_its_message() {
        assert_eq!(
            Error::Source(SourceError::Other("manifest error: bad".into())).to_string(),
            "manifest error: bad"
        );
    }

    #[test]
    fn tap_error_includes_message() {
        assert_eq!(
            Error::Decode("boom".into()).to_string(),
            "decode error: boom"
        );
    }

    #[test]
    fn output_error_has_stable_message() {
        assert_eq!(
            Error::Output("Audio device has been disconnected or stalled".into()).to_string(),
            "Audio device has been disconnected or stalled"
        );
    }

    #[test]
    fn unsupported_error_has_stable_message() {
        assert_eq!(
            Error::Unsupported("he-aac".into()).to_string(),
            "unsupported audio: he-aac"
        );
    }

    #[test]
    fn unavailable_error_has_stable_message() {
        assert_eq!(
            Error::Unavailable("lossless".into()).to_string(),
            "track unavailable at lossless; enable fallback or lower the streaming quality"
        );
    }

    #[test]
    fn forbidden_and_not_found_are_track_unavailable() {
        assert!(Error::Source(SourceError::Unavailable("forbidden".into())).is_track_unavailable());
        assert!(Error::Source(SourceError::NotFound("gone".into())).is_track_unavailable());
    }

    #[test]
    fn unsupported_codec_is_track_unavailable() {
        assert!(Error::Unsupported("he-aac".into()).is_track_unavailable());
    }

    #[test]
    fn transient_and_policy_errors_are_not_track_unavailable() {
        assert!(
            !Error::Source(SourceError::Auth("sign in".into())).is_track_unavailable(),
            "auth must stop, not skip"
        );
        assert!(!Error::Fetch("network down".into()).is_track_unavailable());
        assert!(!Error::Decode("boom".into()).is_track_unavailable());
        assert!(!Error::Source(SourceError::Other("bad".into())).is_track_unavailable());
        assert!(!Error::Unavailable("low".into()).is_track_unavailable());
    }

    #[test]
    fn network_failures_are_transient() {
        assert!(Error::Fetch("reset".into()).is_transient());
        assert!(Error::FetchRejected("status 403".into()).is_transient());
        assert!(
            Error::Source(SourceError::Network("tidal error: rate limited".into())).is_transient()
        );
    }

    #[test]
    fn auth_policy_and_decode_failures_are_not_transient() {
        assert!(
            !Error::Source(SourceError::Auth("tidal error: unauthorized".into())).is_transient()
        );
        assert!(
            !Error::Source(SourceError::Unavailable("tidal error: forbidden".into()))
                .is_transient()
        );
        assert!(!Error::Decode("boom".into()).is_transient());
        assert!(!Error::Source(SourceError::Other("bad".into())).is_transient());
        assert!(!Error::Unavailable("low".into()).is_transient());
        assert!(
            !Error::NetworkLost("5 min".into()).is_transient(),
            "a spent wait must not restart"
        );
    }
}
