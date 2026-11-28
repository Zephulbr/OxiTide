use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    /// Shown with reqwest's source chain: its own message for a transport
    /// failure is only "error sending request for url (…)", which hides
    /// whether the cause was a reset, DNS, TLS, or a timeout.
    #[error("http error: {}", display_chain(.0))]
    Http(#[from] reqwest::Error),
    #[error("unauthorized")]
    Unauthorized,
    #[error("forbidden")]
    Forbidden,
    #[error("not found: {0}")]
    NotFound(String),
    #[error("manifest error: {0}")]
    Manifest(String),
    #[error("mpd parse error: {0}")]
    Mpd(String),
    #[error("rate limited")]
    RateLimited,
    #[error("api error {status}: {message}")]
    Api { status: u16, message: String },
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("auth error: {0}")]
    Auth(String),
    #[error("task join error: {0}")]
    Task(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    /// The Connect cloud queue refused a write (`412`): its `If-Match` ETag
    /// is stale because the queue changed since. The cast re-creates it.
    #[error("connect queue changed since its last etag")]
    QueueStale,
    /// The Connect cloud-queue API answered `404` / `410` for a route rather
    /// than for a missing queue or item: TIDAL changed or retired it.
    #[error("tidal connect queue api unavailable (status {status})")]
    ConnectChanged { status: u16 },
}

impl Error {
    /// Whether retrying the same request later could succeed: the network
    /// failed before a response arrived, or TIDAL answered with a rate limit
    /// or a gateway/server hiccup. Auth, permission, not-found, and shape
    /// errors are permanent for that request.
    pub fn is_transient(&self) -> bool {
        match self {
            Error::Http(e) => is_transport(e),
            Error::RateLimited => true,
            Error::Api { status, .. } => matches!(status, 500 | 502 | 503 | 504),
            _ => false,
        }
    }
}

/// The engine shows a source's failure verbatim, so the message carries the
/// full rendering (`tidal error: …`); manifest and MPD errors keep their own
/// `manifest error:` / `mpd parse error:` prefix.
impl From<Error> for oxitide_core::SourceError {
    fn from(error: Error) -> Self {
        use oxitide_core::SourceError;

        let text = format!("tidal error: {error}");
        match &error {
            Error::Unauthorized => SourceError::Auth(text),
            Error::Forbidden => SourceError::Unavailable(text),
            Error::NotFound(_) => SourceError::NotFound(text),
            _ if error.is_transient() => SourceError::Network(text),
            Error::Manifest(_) | Error::Mpd(_) => SourceError::Other(error.to_string()),
            _ => SourceError::Other(text),
        }
    }
}

/// A reqwest failure with no HTTP status: connect, send, body read, or
/// timeout. A stale pooled keep-alive connection lands here too.
pub(crate) fn is_transport(e: &reqwest::Error) -> bool {
    e.status().is_none() && (e.is_connect() || e.is_request() || e.is_body() || e.is_timeout())
}

/// `e` followed by each distinct `source()` message, joined by ": ".
pub(crate) fn display_chain(e: &reqwest::Error) -> String {
    let mut out = e.to_string();
    let mut source = std::error::Error::source(e);
    while let Some(cause) = source {
        let text = cause.to_string();
        if !out.contains(&text) {
            out.push_str(": ");
            out.push_str(&text);
        }
        source = cause.source();
    }
    out
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limited_has_stable_message() {
        assert_eq!(Error::RateLimited.to_string(), "rate limited");
    }

    #[test]
    fn manifest_error_has_stable_message() {
        assert_eq!(
            Error::Manifest("bad".into()).to_string(),
            "manifest error: bad"
        );
    }

    #[test]
    fn mpd_error_has_stable_message() {
        assert_eq!(
            Error::Mpd("boom".into()).to_string(),
            "mpd parse error: boom"
        );
    }

    #[test]
    fn api_error_includes_status_and_message() {
        let e = Error::Api {
            status: 429,
            message: "slow down".into(),
        };
        assert_eq!(e.to_string(), "api error 429: slow down");
    }

    #[test]
    fn rate_limits_and_gateway_errors_are_transient() {
        assert!(Error::RateLimited.is_transient());
        for status in [500, 502, 503, 504] {
            assert!(Error::Api {
                status,
                message: String::new()
            }
            .is_transient());
        }
    }

    #[test]
    fn connect_queue_errors_have_stable_messages_and_are_not_transient() {
        assert_eq!(
            Error::QueueStale.to_string(),
            "connect queue changed since its last etag"
        );
        let changed = Error::ConnectChanged { status: 404 };
        assert_eq!(
            changed.to_string(),
            "tidal connect queue api unavailable (status 404)"
        );
        assert!(!Error::QueueStale.is_transient());
        assert!(!changed.is_transient());
    }

    #[test]
    fn auth_and_lookup_errors_are_not_transient() {
        assert!(!Error::Unauthorized.is_transient());
        assert!(!Error::Forbidden.is_transient());
        assert!(!Error::NotFound("x".into()).is_transient());
        assert!(!Error::Api {
            status: 400,
            message: String::new()
        }
        .is_transient());
    }

    #[test]
    fn source_error_mapping_follows_the_engine_table() {
        use oxitide_core::SourceError;

        let mapped = |error: Error| SourceError::from(error);
        assert!(matches!(mapped(Error::Unauthorized), SourceError::Auth(_)));
        assert!(matches!(
            mapped(Error::Forbidden),
            SourceError::Unavailable(_)
        ));
        assert!(matches!(
            mapped(Error::NotFound("gone".into())),
            SourceError::NotFound(_)
        ));
        assert!(matches!(
            mapped(Error::RateLimited),
            SourceError::Network(_)
        ));
        for status in [500, 502, 503, 504] {
            assert!(
                matches!(
                    mapped(Error::Api {
                        status,
                        message: String::new()
                    }),
                    SourceError::Network(_)
                ),
                "{status}"
            );
        }
        for error in [
            Error::Api {
                status: 429,
                message: String::new(),
            },
            Error::Manifest("bad".into()),
            Error::Mpd("boom".into()),
            Error::Auth("expired".into()),
            Error::Json(serde_json::from_str::<u8>("x").unwrap_err()),
            Error::Io(std::io::Error::other("disk")),
            Error::QueueStale,
            Error::ConnectChanged { status: 410 },
        ] {
            assert!(
                matches!(mapped(error), SourceError::Other(_)),
                "must not be classified"
            );
        }
    }

    #[test]
    fn converted_messages_match_the_engines_rendering() {
        use oxitide_core::SourceError;

        let text = |error: Error| SourceError::from(error).to_string();
        assert_eq!(text(Error::Unauthorized), "tidal error: unauthorized");
        assert_eq!(text(Error::Forbidden), "tidal error: forbidden");
        assert_eq!(
            text(Error::NotFound("gone".into())),
            "tidal error: not found: gone"
        );
        assert_eq!(text(Error::RateLimited), "tidal error: rate limited");
        assert_eq!(
            text(Error::Api {
                status: 500,
                message: "boom".into()
            }),
            "tidal error: api error 500: boom"
        );
        assert_eq!(
            text(Error::Auth("expired".into())),
            "tidal error: auth error: expired"
        );
        assert_eq!(text(Error::Manifest("bad".into())), "manifest error: bad");
        assert_eq!(text(Error::Mpd("boom".into())), "mpd parse error: boom");
    }

    #[test]
    fn converted_errors_keep_the_engines_truth_tables() {
        // The answers the engine gave for the same TIDAL error before it
        // consumed SourceError: is_transient, is_track_unavailable.
        for (error, transient, unavailable) in [
            (Error::Unauthorized, false, false),
            (Error::Forbidden, false, true),
            (Error::NotFound("gone".into()), false, true),
            (Error::RateLimited, true, false),
            (
                Error::Api {
                    status: 503,
                    message: String::new(),
                },
                true,
                false,
            ),
            (
                Error::Api {
                    status: 400,
                    message: String::new(),
                },
                false,
                false,
            ),
            (Error::Manifest("bad".into()), false, false),
            (Error::Mpd("boom".into()), false, false),
            (Error::Auth("expired".into()), false, false),
        ] {
            let source: oxitide_core::SourceError = error.into();
            assert_eq!(source.is_transient(), transient, "{source:?}");
            assert_eq!(source.is_track_unavailable(), unavailable, "{source:?}");
        }
    }

    #[tokio::test]
    async fn connect_failure_is_transient_and_shows_its_cause() {
        // Bind then drop a listener so the port is closed.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let e = reqwest::Client::new()
            .get(format!("http://127.0.0.1:{port}/"))
            .send()
            .await
            .unwrap_err();
        let e = Error::Http(e);
        assert!(e.is_transient());
        let text = e.to_string();
        // reqwest's own message ends at the URL; the cause must follow it.
        assert!(text.contains("/): "), "cause chain missing: {text}");
        assert!(matches!(
            oxitide_core::SourceError::from(e),
            oxitide_core::SourceError::Network(_)
        ));
    }
}
